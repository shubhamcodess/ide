/** A cluster as it is typed, and the profile it makes. */
import type { Cluster, Mechanism, Profile, SecretKind, Security } from "./kafka";

export interface Form {
  /** As it was saved; nothing for a new one. */
  was: { name: string; ws: string } | null;
  name: string;
  /** Only for the open folder; else everywhere. */
  here: boolean;
  bootstrap: string;
  security: Security;
  mechanism: Mechanism;
  username: string;
  token_url: string;
  client_id: string;
  scope: string;
  ca: string;
  cert: string;
  key: string;
  verify: boolean;
  registry: string;
  registry_auth: "none" | "basic" | "bearer";
  registry_user: string;
  registry_ca: string;
  production: boolean;
  writes: boolean;
  color: string;
  /** More settings of the client, a line each: name=value. */
  props: string;
  /** Typed now; one that is kept is never shown. */
  secrets: Record<SecretKind, string>;
  kept: Record<SecretKind, boolean>;
}
export const COLOURS = [
  { value: "", label: "None" },
  { value: "#d93025", label: "Red" },
  { value: "#d07a1c", label: "Amber" },
  { value: "#2e8b57", label: "Green" },
  { value: "#2f7fb5", label: "Blue" },
  { value: "#8a63b8", label: "Violet" },
  { value: "#7a7f87", label: "Grey" },
];

export const formOf = (c?: Cluster): Form => ({
  was: c ? { name: c.name, ws: c.ws } : null,
  name: c?.name ?? "",
  here: !!c?.ws,
  bootstrap: c?.bootstrap.join(", ") ?? "localhost:9092",
  security: c?.security ?? "plaintext",
  mechanism: c?.sasl?.mechanism ?? "SCRAM-SHA-512",
  username: c?.sasl?.username ?? "",
  token_url: c?.sasl?.token_url ?? "",
  client_id: c?.sasl?.client_id ?? "",
  scope: c?.sasl?.scope ?? "",
  ca: c?.tls?.ca ?? "",
  cert: c?.tls?.cert ?? "",
  key: c?.tls?.key ?? "",
  verify: c?.tls?.verify_hostname ?? true,
  registry: c?.registry?.url ?? "",
  registry_auth: c?.registry?.auth ?? "none",
  registry_user: c?.registry?.username ?? "",
  registry_ca: c?.registry?.ca ?? "",
  production: c?.production ?? false,
  writes: c?.writes ?? false,
  color: c?.color ?? "",
  props: Object.entries(c?.props ?? {})
    .map(([k, v]) => `${k}=${v}`)
    .join("\n"),
  secrets: { sasl: "", key: "", registry: "" },
  kept: {
    sasl: !!c?.secrets_set.sasl,
    key: !!c?.secrets_set.key,
    registry: !!c?.secrets_set.registry,
  },
});

export const usesTls = (f: Pick<Form, "security">) => /ssl$/.test(f.security);
export const usesSasl = (f: Pick<Form, "security">) => /^sasl/.test(f.security);
const some = (o: Record<string, string>) =>
  Object.fromEntries(
    Object.entries(o)
      .map(([k, v]) => [k, v.trim()])
      .filter(([, v]) => v),
  );

/** All brokers on this computer: writing asks nothing, unless it is production. */
export const isLocal = (bootstrap: string) => {
  const list = brokers(bootstrap);
  return list.length > 0 && list.every((b) => /^(localhost|127(\.\d+){3}|\[::1\]):\d+$/i.test(b));
};
const brokers = (text: string) => text.split(/[\s,;]+/).filter(Boolean);

/** The profile, or what is missing in it. */
export function profileOf(f: Form): Profile | string {
  const name = f.name.trim();
  if (!name) return "Give the cluster a name.";
  if (!/^[A-Za-z0-9._-]{1,64}$/.test(name))
    return "The name may have letters, digits, dots, dashes and underscores.";
  const bootstrap = brokers(f.bootstrap);
  if (!bootstrap.length) return "Type the address of a broker, like kafka.example.com:9093.";
  const bad = bootstrap.find((b) => !/^[^/]+:\d{1,5}$/.test(b));
  if (bad) return `${bad} needs a port, like ${bad.replace(/[:/].*$/, "") || "localhost"}:9092.`;
  const oauth = f.mechanism === "OAUTHBEARER";
  if (usesSasl(f)) {
    if (oauth && !(f.token_url.trim() && f.client_id.trim()))
      return "Signing in with OAuth needs the token address and the client id.";
    if (oauth && !/^https:/i.test(f.token_url.trim()))
      return "The token address has to begin with https://.";
    if (!oauth && !f.username.trim()) return "Type the user to sign in with.";
  }
  if (usesTls(f) && !!f.cert.trim() !== !!f.key.trim())
    return "Your own certificate and its key belong together: choose both files.";
  const registry = f.registry.trim();
  if (registry && !/^https?:\/\//i.test(registry))
    return "The schema registry's address has to begin with https:// or http://.";
  if (registry && f.registry_auth === "basic" && !f.registry_user.trim())
    return "Type the user of the schema registry.";
  const lines = f.props.split("\n").filter((l) => l.trim());
  const odd = lines.find((l) => !/^\s*[\w.]+\s*=/.test(l));
  if (odd) return `“${odd.trim()}” should be like isolation.level=read_committed.`;
  const props = Object.fromEntries(
    lines.map((l) => [l.slice(0, l.indexOf("=")).trim(), l.slice(l.indexOf("=") + 1).trim()]),
  );
  return {
    name,
    bootstrap,
    security: f.security,
    ...(usesSasl(f)
      ? {
          sasl: {
            mechanism: f.mechanism,
            ...some(
              oauth
                ? { token_url: f.token_url, client_id: f.client_id, scope: f.scope }
                : { username: f.username },
            ),
          },
        }
      : {}),
    ...(usesTls(f)
      ? { tls: { ...some({ ca: f.ca, cert: f.cert, key: f.key }), verify_hostname: f.verify } }
      : {}),
    ...(registry
      ? {
          registry: {
            url: registry,
            auth: f.registry_auth,
            ...some({
              username: f.registry_auth === "basic" ? f.registry_user : "",
              ca: f.registry_ca,
            }),
          },
        }
      : {}),
    writes: f.writes,
    production: f.production,
    ...(f.color ? { color: f.color } : {}),
    ...(Object.keys(props).length ? { props } : {}),
  };
}
/** The secrets this profile can use at all. */
export const secretsOf = (f: Form): SecretKind[] => [
  ...(usesSasl(f) ? (["sasl"] as const) : []),
  ...(usesTls(f) && f.key.trim() ? (["key"] as const) : []),
  ...(f.registry.trim() && f.registry_auth !== "none" ? (["registry"] as const) : []),
];
