import type { DevStackConfig } from "@oisin-ee/dev-stack";

const services = ["db", "auth-db", "auth", "auth-gateway", "mailpit"];

const devStack: DevStackConfig = {
  slug: "dogsled",
  mainPortBase: 9150,
  stacks: ["e2e"],
  ports: [
    "DOGSLED_API_PORT",
    "DOGSLED_AUTH_PORT",
    "DOGSLED_MAILPIT_HTTP_PORT",
    "DOGSLED_MAILPIT_SMTP_PORT",
    "DOGSLED_DB_PORT",
    "DOGSLED_FGA_HTTP_PORT",
    "DOGSLED_FGA_GRPC_PORT",
    "DOGSLED_WEB_PORT",
    "DOGSLED_SITE_PORT",
    "DOGSLED_SUPERVISOR_PORT",
  ],
  lifecycle: {
    services,
    envFiles: [".env.dev"],
    supervisorPort: "DOGSLED_SUPERVISOR_PORT",
  },
  environment: ({ name, port, portless }) => ({
    COMPOSE_FILE: "docker-compose.yml",
    COMPOSE_ENV_FILES: `.env.dev,.dev-environment/.env${name === "dev" ? "" : `.${name}`}`,
    DATABASE_URL: `postgres://dogsled:dogsled@127.0.0.1:${port.DOGSLED_DB_PORT}/dogsled`,
    PORT: port.DOGSLED_API_PORT,
    BINDING: "0.0.0.0",
    SUPABASE_URL: `http://127.0.0.1:${port.DOGSLED_AUTH_PORT}`,
    ANDROID_API_URL: `http://10.0.2.2:${port.DOGSLED_API_PORT}`,
    ANDROID_SUPABASE_URL: `http://10.0.2.2:${port.DOGSLED_AUTH_PORT}`,
    DOGSLED_STACK_API_URL: `http://127.0.0.1:${port.DOGSLED_API_PORT}`,
    DOGSLED_STACK_AUTH_URL: `http://127.0.0.1:${port.DOGSLED_AUTH_PORT}`,
    E2E_API_URL: portless["apps/api"].url,
    E2E_API_READY_URL: `${portless["apps/api"].url}/_readiness`,
    SMTP_HOST: "127.0.0.1",
    SMTP_PORT: port.DOGSLED_MAILPIT_SMTP_PORT,
    MAILPIT_URL: `http://127.0.0.1:${port.DOGSLED_MAILPIT_HTTP_PORT}`,
    APP_URL: portless["apps/web"].url,
    WEB_NAME: portless["apps/web"].name,
    API_NAME: portless["apps/api"].name,
  }),
};

export default devStack;
