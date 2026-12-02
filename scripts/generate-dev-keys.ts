import {
  createHmac,
  generateKeyPairSync,
  randomBytes,
  randomUUID,
} from "node:crypto";
import { writeFile } from "node:fs/promises";

const secret = randomBytes(48).toString("hex");
const token = (role: string) => {
  const encode = (value: unknown) =>
    Buffer.from(JSON.stringify(value)).toString("base64url");
  const body = `${encode({ alg: "HS256", typ: "JWT" })}.${encode({ role, iss: "supabase", iat: Math.floor(Date.now() / 1000), exp: Math.floor(Date.now() / 1000) + 315360000 })}`;
  return `${body}.${createHmac("sha256", secret).update(body).digest("base64url")}`;
};
// Node pads P-256 coordinates and the private scalar to 32 bytes.
const { d, x, y } = generateKeyPairSync("ec", {
  namedCurve: "P-256",
}).privateKey.export({ format: "jwk" });
const key = {
  alg: "ES256",
  crv: "P-256",
  d,
  ext: true,
  key_ops: ["sign", "verify"],
  kid: randomUUID(),
  kty: "EC",
  use: "sig",
  x,
  y,
};
try {
  await writeFile(
    ".env.dev",
    [
      `JWT_SECRET=${secret}`,
      `SUPABASE_PUBLISHABLE_KEY=${token("anon")}`,
      `SUPABASE_SERVICE_ROLE_KEY=${token("service_role")}`,
      `GOTRUE_JWT_KEYS='${JSON.stringify([key])}'`,
      `SEND_EMAIL_HOOK_SECRET=v1,whsec_${randomBytes(32).toString("base64")}`,
      "",
    ].join("\n"),
    { flag: "wx", mode: 0o600 }
  );
} catch (error) {
  if (error instanceof Error && "code" in error && error.code === "EEXIST") {
    // Preserve the existing checkout credentials.
  } else {
    throw error;
  }
}
