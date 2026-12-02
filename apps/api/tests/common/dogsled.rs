// A real `dogsled web` for the gateway tests: the binary that
// `DOGSLED_TEST_BIN` names, with its own state and config, and both its
// listeners on ports that the system chose. `dogsled serve` does not run, so
// the portal reports that observation is unavailable.
// tests/gateway.rs includes this file.
//
// The process ends with its test. `Upstream` owns it from the moment it is
// spawned, so a normal end, a failed assertion and a panic, also one inside
// `Dogsled::start`, kill it and wait for it. Keep each `Dogsled` in a local
// binding of its test, never in a static or a leaked value. On Linux the
// kernel also kills it when the test's thread ends, so a killed test binary
// leaves no process (`PR_SET_PDEATHSIG`). macOS has no such signal: there
// the process stays in the test binary's process group, which a terminal
// interrupt or a group kill reaches.

/// The `dogsled web` process. Dropping it kills the process and waits for it.
struct Upstream(std::process::Child);

impl Drop for Upstream {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// One `dogsled web` process. Dropping it stops the process and removes its files.
struct Dogsled {
    child: Upstream,
    dir: std::path::PathBuf,
    gateway: u16,
    token: String,
    client: reqwest::Client,
}

impl Dogsled {
    fn start() -> Self {
        use std::io::BufRead;
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let binary = std::env::var_os("DOGSLED_TEST_BIN").expect(
            "DOGSLED_TEST_BIN must name a built dogsled binary: \
             run `cargo build --locked -p dogsled`, then set \
             DOGSLED_TEST_BIN=\"$PWD/target/debug/dogsled\"",
        );
        // Short, because the state directory holds Unix sockets.
        let dir = std::env::temp_dir().join(format!(
            "gw-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["state", "home"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(
            dir.join("config.toml"),
            "[update]\nmode = \"off\"\n\n[web]\nport = 0\ngateway_port = 0\n",
        )
        .unwrap();
        let mut command = std::process::Command::new(&binary);
        command
            .arg("web")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", dir.join("home"))
            .env("DOGSLED_STATE", dir.join("state"))
            .env("DOGSLED_CONFIG", dir.join("config.toml"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::fs::File::create(dir.join("web.stderr")).unwrap());
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            let parent = std::process::id();
            // SAFETY: between fork and exec the closure calls only `prctl` and
            // `getppid`, which are async-signal-safe, and allocates nothing.
            unsafe {
                command.pre_exec(move || {
                    // The kernel kills the process when the spawning thread,
                    // the test's thread, ends.
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    // The test binary ended before the signal was set.
                    if u32::try_from(libc::getppid()).ok() != Some(parent) {
                        return Err(std::io::ErrorKind::BrokenPipe.into());
                    }
                    Ok(())
                });
            }
        }
        let mut child = Upstream(
            command
                .spawn()
                .unwrap_or_else(|error| panic!("start {}: {error}", binary.to_string_lossy())),
        );
        let stdout = child.0.stdout.take().unwrap();
        let (sender, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        let stderr = dir.join("web.stderr");
        let port = |prefix: &str| -> u16 {
            let line = lines
                .recv_timeout(std::time::Duration::from_secs(30))
                .unwrap_or_else(|error| {
                    panic!(
                        "dogsled web did not start: {error}; {}",
                        std::fs::read_to_string(&stderr).unwrap_or_default()
                    )
                });
            line.strip_prefix(prefix)
                .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|port| port.parse().ok())
                .unwrap_or_else(|| panic!("unexpected dogsled web line: {line}"))
        };
        // The loopback entrance comes first; the gateway does not use it.
        port("dogsled web on http://127.0.0.1:");
        let gateway = port("dogsled web gateway on http://127.0.0.1:");
        let token = std::fs::read_to_string(dir.join("state/web/token"))
            .unwrap()
            .trim_end()
            .to_owned();
        // reqwest takes TLS from the process provider, which `App::after_context`
        // installs. The fixture's client can come first.
        drop(rustls::crypto::ring::default_provider().install_default());
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        Self {
            child,
            dir,
            gateway,
            token,
            client,
        }
    }

    /// The token-only entrance, as `settings.gateway.entrance` names it.
    fn entrance(&self) -> String {
        format!("127.0.0.1:{}", self.gateway)
    }

    /// The portal token file, as `settings.gateway.token_path` names it.
    fn token_path(&self) -> std::path::PathBuf {
        self.dir.join("state/web/token")
    }

    /// A request straight to the entrance with the portal token.
    fn direct(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("http://{}{path}", self.entrance()))
            .bearer_auth(&self.token)
    }

    /// Submit a plan of `session` and return its review id.
    async fn submit(&self, session: &str, name: &str) -> String {
        let submitted: serde_json::Value = self
            .direct(reqwest::Method::POST, "/api/reviews")
            .json(&serde_json::json!({
                "path": format!("/tmp/plans/{name}.md"),
                "content": format!("# {name}\n"),
                "pane": "%1",
                "session": session,
                "cwd": "/tmp",
            }))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        submitted["id"].as_str().unwrap().to_owned()
    }

    /// Submit a plan of `session` and approve it with `notes`, so the session's
    /// decision stream has one event.
    async fn decide(&self, session: &str, notes: &str) {
        let id = self.submit(session, notes).await;
        self.direct(reqwest::Method::POST, &format!("/api/reviews/{id}/approve"))
            .json(&serde_json::json!({ "notes": notes }))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }
}

impl Drop for Dogsled {
    fn drop(&mut self) {
        drop(self.child.0.kill());
        drop(self.child.0.wait());
        drop(std::fs::remove_dir_all(&self.dir));
    }
}
