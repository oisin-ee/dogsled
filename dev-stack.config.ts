import type { DevStackConfig } from "@oisin-ee/dev-stack";

const devStack: DevStackConfig = {
  slug: "dogsled",
  mainPortBase: 9150,
  stacks: ["e2e"],
  // The native API origin stays separate from the loopback portal.
  ports: [
    "DOGSLED_API_PORT",
    "DOGSLED_DEV_WEB_PORT",
    "DOGSLED_WEB_PORT",
    "DOGSLED_SUPERVISOR_PORT",
  ],
  environment: ({ name, port, portless }) => {
    const serve = `${import.meta.dirname}/target/dev-serve/${name}`;
    return {
      ANDROID_API_URL: `http://10.0.2.2:${port.DOGSLED_API_PORT}`,
      DOGSLED_STACK_API_URL: `http://127.0.0.1:${port.DOGSLED_API_PORT}`,
      WEB_NAME: portless["apps/web"].name,
      DOGSLED_DEV_SERVE: serve,
      DOGSLED_STATE: `${serve}/state`,
      DOGSLED_CONFIG: `${serve}/config.toml`,
    };
  },
};

export default devStack;
