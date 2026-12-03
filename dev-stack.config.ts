import type { DevStackConfig } from "@oisin-ee/dev-stack";

const services = ["db", "auth-db", "auth", "auth-gateway", "mailpit"];

const devStack: DevStackConfig = {
  slug: "dogsled",
  mainPortBase: 9150,
  stacks: ["e2e"],
  // The order fixes each port: on the main checkout the API is 9150 and the
  // supervisor 9159. DOGSLED_AUTH_PORT is the front door of the release-built
  // shell. DOGSLED_DEV_WEB_PORT and DOGSLED_GATEWAY_PORT are the loopback and
  // gateway entrances of the stack's own `dogsled web`. DOGSLED_WEB_PORT is
  // the hot-reload screen.
  ports: [
    "DOGSLED_API_PORT",
    "DOGSLED_AUTH_PORT",
    "DOGSLED_MAILPIT_HTTP_PORT",
    "DOGSLED_MAILPIT_SMTP_PORT",
    "DOGSLED_DB_PORT",
    "DOGSLED_DEV_WEB_PORT",
    "DOGSLED_GATEWAY_PORT",
    "DOGSLED_WEB_PORT",
    "DOGSLED_SITE_PORT",
    "DOGSLED_SUPERVISOR_PORT",
  ],
  lifecycle: {
    services,
    envFiles: [".env.dev"],
    supervisorPort: "DOGSLED_SUPERVISOR_PORT",
  },
  environment: ({ name, port, portless }) => {
    // The stack's private Dogsled publication: its ledger, config, Herdr and
    // HOME. Nothing of the operator's Dogsled or Herdr is read or written.
    const serve = `${import.meta.dirname}/target/dev-serve/${name}`;
    const frontDoor = `http://127.0.0.1:${port.DOGSLED_AUTH_PORT}`;
    return {
      COMPOSE_FILE: "docker-compose.yml",
      COMPOSE_ENV_FILES: `.env.dev,.dev-environment/.env${name === "dev" ? "" : `.${name}`}`,
      DATABASE_URL: `postgres://dogsled:dogsled@127.0.0.1:${port.DOGSLED_DB_PORT}/dogsled`,
      PORT: port.DOGSLED_API_PORT,
      BINDING: "0.0.0.0",
      // The front door (compose/auth.Caddyfile): Auth below /auth/v1, and the
      // API, with the release-built shell, at every other path.
      SUPABASE_URL: frontDoor,
      RELEASE_APP_URL: frontDoor,
      ANDROID_API_URL: `http://10.0.2.2:${port.DOGSLED_API_PORT}`,
      ANDROID_SUPABASE_URL: `http://10.0.2.2:${port.DOGSLED_AUTH_PORT}`,
      DOGSLED_STACK_API_URL: `http://127.0.0.1:${port.DOGSLED_API_PORT}`,
      DOGSLED_STACK_AUTH_URL: `http://127.0.0.1:${port.DOGSLED_AUTH_PORT}`,
      E2E_API_URL: portless["apps/api"].url,
      E2E_API_READY_URL: `${portless["apps/api"].url}/_readiness`,
      SMTP_HOST: "127.0.0.1",
      SMTP_PORT: port.DOGSLED_MAILPIT_SMTP_PORT,
      MAILPIT_URL: `http://127.0.0.1:${port.DOGSLED_MAILPIT_HTTP_PORT}`,
      // The hot-reload screen's origin, for the API's development CORS.
      APP_URL: portless["apps/web"].url,
      WEB_NAME: portless["apps/web"].name,
      API_NAME: portless["apps/api"].name,
      DOGSLED_DEV_SERVE: serve,
      DOGSLED_STATE: `${serve}/state`,
      DOGSLED_CONFIG: `${serve}/config.toml`,
      DOGSLED_GATEWAY_TOKEN_PATH: `${serve}/state/web/token`,
      DOGSLED_GATEWAY_OWNER: "owner@example.test",
    };
  },
};

export default devStack;
