// The App Store Connect steps of scripts/testflight.sh. Each phase prints its
// result last on standard output; progress goes to standard error.
//   preflight  prints `archive`, or `skip` when a rerun finds this build
//   profile    installs the App Store profile and prints its name
//   verify     waits until the internal group can test the build
import { createPrivateKey, sign } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

const app = "6845129574";
const bundle = "ee.dogsled.ios";
const groupName = "Momokaya";
const profileName = "Dogsled TestFlight";
const origin = "https://api.appstoreconnect.apple.com";
const profileFolders = [
  join(homedir(), "Library/MobileDevice/Provisioning Profiles"),
  join(homedir(), "Library/Developer/Xcode/UserData/Provisioning Profiles"),
];

const base64url = (value) =>
  Buffer.from(JSON.stringify(value)).toString("base64url");

// Team API keys use ES256. JWS uses the P1363 signature, not DER.
function token(key, keyId, issuer) {
  const iat = Math.floor(Date.now() / 1000);
  const header = base64url({ alg: "ES256", kid: keyId, typ: "JWT" });
  const claims = base64url({
    aud: "appstoreconnect-v1",
    exp: iat + 120,
    iat,
    iss: issuer,
  });
  const message = `${header}.${claims}`;
  const signature = sign("sha256", Buffer.from(message), {
    dsaEncoding: "ieee-p1363",
    key,
  });
  return `${message}.${signature.toString("base64url")}`;
}

class ApiError extends Error {
  constructor(method, pathname, status) {
    super(`App Store Connect ${method} ${pathname}: HTTP ${status}.`);
    this.status = status;
  }
}

function apiClient(key, keyId, issuer) {
  return async (method, path, body) => {
    const url = new URL(path, origin);
    if (url.origin !== origin || !url.pathname.startsWith("/v1/")) {
      throw new Error("App Store Connect returned an unexpected API URL.");
    }
    const response = await fetch(url, {
      body: body === undefined ? undefined : JSON.stringify(body),
      headers: {
        Authorization: `Bearer ${token(key, keyId, issuer)}`,
        "Content-Type": "application/json",
      },
      method,
      redirect: "error",
      signal: AbortSignal.timeout(30_000),
    });
    if (!response.ok) {
      throw new ApiError(method, url.pathname, response.status);
    }
    return response.status === 204 ? undefined : response.json();
  };
}

const query = (path, params) => `${path}?${new URLSearchParams(params)}`;

async function list(api, path) {
  const resources = [];
  for (let next = path; next;) {
    const page = await api("GET", next);
    resources.push(...page.data);
    next = page.links?.next;
  }
  return resources;
}

async function waitFor(description, minutes, probe) {
  const deadline = Date.now() + minutes * 60_000;
  while (Date.now() < deadline) {
    const result = await probe();
    if (result) {
      return result;
    }
    await delay(15_000);
  }
  throw new Error(`Timed out waiting for ${description}.`);
}

// Reads the team API key, the version, and the build number from the
// environment, and checks that the key reaches Dogsled's app record.
async function connect() {
  const {
    ASC_ISSUER_ID: issuer,
    ASC_KEY_ID: keyId,
    ASC_KEY_PATH: keyPath,
    BUILD_NUMBER: buildNumber,
    VERSION: version,
  } = process.env;
  if (!issuer || !keyId || !keyPath || !version || !buildNumber) {
    throw new Error(
      "Set ASC_KEY_PATH, ASC_KEY_ID, ASC_ISSUER_ID, VERSION, and BUILD_NUMBER."
    );
  }
  const api = apiClient(
    createPrivateKey(await readFile(keyPath)),
    keyId,
    issuer
  );
  const { data } = await api(
    "GET",
    query(`/v1/apps/${app}`, { "fields[apps]": "bundleId" })
  );
  if (data.attributes.bundleId !== bundle) {
    throw new Error(
      `App Store Connect app ${app} must have the bundle ${bundle}.`
    );
  }
  return { api, buildNumber, version };
}

// The build carries the private origin, so only the owner's internal group
// may receive it.
async function findGroup(api) {
  const groups = await list(
    api,
    query(`/v1/apps/${app}/betaGroups`, {
      "fields[betaGroups]": "name,isInternalGroup,hasAccessToAllBuilds",
      limit: "200",
    })
  );
  const matches = groups.filter((group) => group.attributes.name === groupName);
  const [group] = matches;
  if (matches.length !== 1 || group.attributes.isInternalGroup !== true) {
    throw new Error(
      `Expected exactly one group named ${groupName}, and it must be internal.`
    );
  }
  if (
    groups.some(
      (other) =>
        other.id !== group.id &&
        other.attributes.isInternalGroup === true &&
        other.attributes.hasAccessToAllBuilds !== false
    )
  ) {
    throw new Error(
      `Another internal group can receive every build. Only ${groupName} may.`
    );
  }
  return group;
}

async function findBuild(api, version, buildNumber) {
  const { data: builds } = await api(
    "GET",
    query("/v1/builds", {
      "fields[builds]": "version,processingState,buildAudienceType,expired",
      "filter[app]": app,
      "filter[preReleaseVersion.platform]": "IOS",
      "filter[preReleaseVersion.version]": version,
      "filter[version]": buildNumber,
      limit: "2",
    })
  );
  const [build] = builds;
  if (
    builds.length > 1 ||
    (build && build.attributes.version !== buildNumber)
  ) {
    throw new Error(
      `Unexpected iOS build match for ${version} (${buildNumber}).`
    );
  }
  return build;
}

async function groupHasBuild(api, groupId, buildId) {
  const { data } = await api(
    "GET",
    query("/v1/builds", {
      "fields[builds]": "version",
      "filter[app]": app,
      "filter[betaGroups]": groupId,
      "filter[id]": buildId,
    })
  );
  return data.some((build) => build.id === buildId);
}

async function preflight({ api, buildNumber, version }) {
  await findGroup(api);
  const build = await findBuild(api, version, buildNumber);
  if (!build) {
    console.log("archive");
    return;
  }
  const { buildAudienceType, expired, processingState } = build.attributes;
  if (
    buildAudienceType !== "INTERNAL_ONLY" ||
    expired !== false ||
    !["PROCESSING", "VALID"].includes(processingState)
  ) {
    throw new Error(
      `iOS ${version} (${buildNumber}) already exists as ${processingState}, ${buildAudienceType}, expired=${expired}. Start a new run.`
    );
  }
  console.error(
    `iOS ${version} (${buildNumber}) is already uploaded. Verifying it.`
  );
  console.log("skip");
}

async function findBundleId(api) {
  const bundleIds = await list(
    api,
    query("/v1/bundleIds", {
      "fields[bundleIds]": "identifier",
      "filter[identifier]": bundle,
      limit: "200",
    })
  );
  const matches = bundleIds.filter(
    (item) => item.attributes.identifier === bundle
  );
  if (matches.length !== 1) {
    throw new Error(`Expected one App ID for ${bundle}.`);
  }
  return matches[0].id;
}

// Reuses the active profile for the certificate. Apple invalidates a profile
// when the App ID's capabilities change, so a stale one is replaced.
async function currentProfile(api, certificateId) {
  const page = await api(
    "GET",
    query("/v1/profiles", {
      "fields[profiles]": "name,profileState,profileContent,uuid,certificates",
      "filter[name]": profileName,
      include: "certificates",
      limit: "20",
    })
  );
  const named = page.data.filter(
    (item) => item.attributes.name === profileName
  );
  const active = named.find(
    (item) =>
      item.attributes.profileState === "ACTIVE" &&
      item.relationships.certificates.data.some(
        (certificate) => certificate.id === certificateId
      )
  );
  if (active) {
    return active;
  }
  for (const stale of named) {
    try {
      await api("DELETE", `/v1/profiles/${encodeURIComponent(stale.id)}`);
    } catch (error) {
      if (!(error instanceof ApiError && error.status === 404)) {
        throw error;
      }
    }
  }
  const { data } = await api("POST", "/v1/profiles", {
    data: {
      attributes: { name: profileName, profileType: "IOS_APP_STORE" },
      relationships: {
        bundleId: { data: { id: await findBundleId(api), type: "bundleIds" } },
        certificates: { data: [{ id: certificateId, type: "certificates" }] },
      },
      type: "profiles",
    },
  });
  return data;
}

async function profile({ api }) {
  const certificateId = process.env.ASC_DISTRIBUTION_CERT_ID;
  if (!certificateId) {
    throw new Error(
      "Set ASC_DISTRIBUTION_CERT_ID to the Apple Distribution certificate."
    );
  }
  const { data: certificate } = await api(
    "GET",
    query(`/v1/certificates/${encodeURIComponent(certificateId)}`, {
      "fields[certificates]": "certificateType,expirationDate",
    })
  );
  const { certificateType, expirationDate } = certificate.attributes;
  if (
    certificateType !== "DISTRIBUTION" ||
    Date.parse(expirationDate) <= Date.now()
  ) {
    throw new Error(
      "ASC_DISTRIBUTION_CERT_ID must name an unexpired Apple Distribution certificate."
    );
  }
  const current = await currentProfile(api, certificateId);
  const content = Buffer.from(current.attributes.profileContent, "base64");
  for (const folder of profileFolders) {
    await mkdir(folder, { recursive: true });
    await writeFile(
      join(folder, `${current.attributes.uuid}.mobileprovision`),
      content
    );
  }
  console.log(profileName);
}

async function verify({ api, buildNumber, version }) {
  const group = await findGroup(api);
  console.error(
    `Waiting for iOS ${version} (${buildNumber}) to finish processing.`
  );
  const build = await waitFor(
    "App Store Connect build processing",
    30,
    async () => {
      const candidate = await findBuild(api, version, buildNumber);
      if (!candidate || candidate.attributes.processingState === "PROCESSING") {
        return null;
      }
      const { buildAudienceType, expired, processingState } =
        candidate.attributes;
      if (
        processingState !== "VALID" ||
        buildAudienceType !== "INTERNAL_ONLY" ||
        expired !== false
      ) {
        throw new Error(
          `Expected a valid, unexpired INTERNAL_ONLY build; got ${processingState}, ${buildAudienceType}, expired=${expired}.`
        );
      }
      return candidate;
    }
  );
  const inGroup = () => groupHasBuild(api, group.id, build.id);
  if (group.attributes.hasAccessToAllBuilds !== true && !(await inGroup())) {
    await api(
      "POST",
      `/v1/betaGroups/${encodeURIComponent(group.id)}/relationships/builds`,
      {
        data: [{ id: build.id, type: "builds" }],
      }
    );
  }
  await waitFor(
    `the build in the internal group ${groupName}`,
    10,
    async () => {
      const { data } = await api(
        "GET",
        `/v1/builds/${encodeURIComponent(build.id)}/buildBetaDetail`
      );
      const state = data.attributes.internalBuildState;
      if (
        [
          "EXPIRED",
          "MISSING_EXPORT_COMPLIANCE",
          "PROCESSING_EXCEPTION",
        ].includes(state)
      ) {
        throw new Error(`Internal TestFlight is not available: ${state}.`);
      }
      return state === "IN_BETA_TESTING" && (await inGroup());
    }
  );
  console.error(
    `Verified iOS ${version} (${buildNumber}): VALID, INTERNAL_ONLY, IN_BETA_TESTING in ${groupName}.`
  );
}

const phases = { preflight, profile, verify };
try {
  const phase = phases[process.argv[2]];
  if (!phase) {
    throw new Error(`Expected one of: ${Object.keys(phases).join(", ")}.`);
  }
  await phase(await connect());
} catch (error) {
  console.error(`App Store Connect: ${error.message}`);
  process.exitCode = 1;
}
