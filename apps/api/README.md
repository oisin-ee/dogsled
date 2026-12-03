# API

The Loco API in this folder is the Dogsled gateway. It verifies Auth sessions, sends the sign-in mail through the Auth email hook, and forwards an owner's requests to `dogsled web`. Its migrations are in `migration/`.

## Gateway image

Each stable release publishes `ghcr.io/oisin-ee/dogsled-gateway:<vX.Y.Z>` and `:<full commit SHA>` for `linux/amd64`. `.github/workflows/publish-gateway-image.yml` builds it from `apps/api/Dockerfile` before the release is announced. No tag moves, and prereleases publish no image.

The image holds `api-cli` and `config/` only, and no portal bundle. It runs as user `10001:10001` and listens on port 5150. It runs `api-cli start --environment production`, which reads `config/production.yaml` and migrates its own database at start.

Build it locally from the repository root:

```sh
docker build --platform linux/amd64 -t dogsled-gateway:check -f apps/api/Dockerfile .
```

The build fails when `ldd` finds a missing library in the runtime image.

### Environment

A variable without a default is required. When one is missing, the start stops with an error that names it. The start also refuses an empty or malformed address, hook secret, sender, owner, entrance, portal token, or SMTP password.

| Variable | Default | Use |
| --- | --- | --- |
| `DATABASE_URL` | required | Postgres connection URL |
| `SUPABASE_URL` | required | Public Auth address: the issuer of each token and the base of the sign-in link |
| `AUTH_INTERNAL_BASE` | required | GoTrue API base that the gateway calls for the keys and `/user`, for example an address inside the cluster |
| `SUPABASE_PUBLISHABLE_KEY` | empty | `apikey` header of the `/user` call |
| `SEND_EMAIL_HOOK_SECRET` | required | `v1,whsec_<base64>` secret of the Auth send-email hook |
| `MAIL_FROM` | required | Sender of the sign-in mail |
| `RESEND_API_KEY` | required | SMTP password |
| `SMTP_HOST` | `smtp.resend.com` | SMTP host, implicit TLS |
| `SMTP_PORT` | `465` | SMTP port |
| `SMTP_USER` | `resend` | SMTP user |
| `DOGSLED_GATEWAY_OWNER` | required | The owner's email, as Auth stores it |
| `DOGSLED_GATEWAY_ENTRANCE` | required | IP socket address of the `dogsled web` gateway entrance, with a non-zero port |
| `DOGSLED_GATEWAY_TOKEN_PATH` | required | Absolute path of a readable file that holds the portal token |
| `BINDING` | `0.0.0.0` | Listen address |
| `PORT` | `5150` | Listen port |
| `LOG_LEVEL` | `info` | Log level; the logs are JSON |

`SUPABASE_URL` stays the public address in every check of a token. `AUTH_INTERNAL_BASE` changes only where the gateway sends its own Auth calls, and it never comes from a request.
