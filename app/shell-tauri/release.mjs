// Packages the app for the system this runs on, with its daemon, signed for
// updates (northstar §17.7, ADR-0146).
//
//   node app/shell-tauri/release.mjs --notes <file> [--config <json file>] [--out <dir>]
//   node app/shell-tauri/release.mjs --list <base address> --channel stable|beta [--out <dir>]
//
// The first needs TAURI_SIGNING_PRIVATE_KEY (or ..._PATH) and, if the key has
// one, TAURI_SIGNING_PRIVATE_KEY_PASSWORD. The second joins what was packaged on
// each system into the list that installed apps read.
import { execFileSync } from "node:child_process";
import {
	copyFileSync,
	existsSync,
	mkdirSync,
	readdirSync,
	readFileSync,
	rmSync,
	statSync,
	writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const shell = dirname(fileURLToPath(import.meta.url));
const root = resolve(shell, "../..");
const ui = join(root, "app/ui");
const win = process.platform === "win32";

const arg = (name) => {
	const i = process.argv.indexOf(`--${name}`);
	return i < 0 ? undefined : process.argv[i + 1];
};
const fail = (why) => {
	console.error(why);
	process.exit(1);
};
const run = (cmd, args, opt = {}) => {
	try {
		execFileSync(cmd, args, {
			cwd: root,
			stdio: "inherit",
			shell: win && cmd === "npm",
			...opt,
		});
	} catch {
		fail(
			`Stopped: ${basename(cmd)} ${args[0]} did not work. Nothing was packaged.`,
		);
	}
};
const out = resolve(arg("out") ?? join(root, "target/packages"));
const read = (f) => JSON.parse(readFileSync(f, "utf8"));

const base = arg("list");
if (base) list(base.replace(/\/+$/, ""), arg("channel") ?? "beta");
else pack();

function pack() {
	const env = { ...process.env };
	// `tauri build` knows only the first of the two, and takes a path in it as well.
	env.TAURI_SIGNING_PRIVATE_KEY ||= env.TAURI_SIGNING_PRIVATE_KEY_PATH;
	if (!env.TAURI_SIGNING_PRIVATE_KEY)
		fail("No key to sign with: set TAURI_SIGNING_PRIVATE_KEY_PATH.");
	const extra = arg("config") ? read(resolve(arg("config"))) : {};
	const conf = read(join(shell, "tauri.conf.json"));
	const of = (o) => o.plugins?.updater ?? {};
	const said = { ...of(conf), ...of(extra) };
	if (!said.pubkey || !said.address)
		fail(
			"This build would never find an update: UPDATE_KEY and UPDATE_ADDRESS in core-product are empty.",
		);
	const notes = arg("notes")
		? readFileSync(resolve(arg("notes")), "utf8").trim()
		: fail("--notes is missing.");

	const triple = /^host: (.+)$/m.exec(
		execFileSync("rustc", ["-vV"], { encoding: "utf8" }),
	)[1];
	const exe = win ? ".exe" : "";
	run("npm", ["--prefix", ui, "run", "-s", "build"]);
	const version = extra.version ?? conf.version;
	run("cargo", ["build", "--locked", "--release", "-p", "daemon"]);
	mkdirSync(join(shell, "binaries"), { recursive: true });
	copyFileSync(
		join(root, "target/release", `daemon${exe}`),
		join(shell, "binaries", `daemon-${triple}${exe}`),
	);
	const kinds = {
		darwin: ["app", "dmg"],
		win32: ["nsis"],
		linux: ["appimage"],
	}[process.platform];
	const overlay = {
		bundle: {
			active: true,
			targets: kinds,
			externalBin: ["binaries/daemon"],
			createUpdaterArtifacts: true,
			category: "DeveloperTool",
			macOS: {
				signingIdentity: env.APPLE_SIGNING_IDENTITY ?? "-",
				minimumSystemVersion: "12.0",
			},
			windows: { nsis: { installMode: "currentUser" } },
		},
	};
	const bundles = join(root, "target/release/bundle");
	// Packages of earlier versions must not get into this one.
	rmSync(bundles, { recursive: true, force: true });
	const args = ["build", "--ci", "--config", JSON.stringify(overlay)];
	if (arg("config")) args.push("--config", JSON.stringify(extra));
	run(
		process.execPath,
		[join(ui, "node_modules/@tauri-apps/cli/tauri.js"), ...args],
		{
			cwd: shell,
			env,
		},
	);

	const files = readdirSync(bundles, { recursive: true })
		.map((f) => join(bundles, String(f)))
		.filter(
			(f) =>
				/\.(dmg|app\.tar\.gz|exe|AppImage)(\.sig)?$/.test(f) &&
				statSync(f).isFile(),
		);
	const sig =
		files.find((f) => f.endsWith(".sig")) ??
		fail("The package was not signed.");
	const os = { darwin: "darwin", win32: "windows", linux: "linux" }[
		process.platform
	];
	const target = `${os}-${triple.split("-")[0]}`;
	const to = join(out, version);
	mkdirSync(to, { recursive: true });
	// One name for each system and chip, without blanks.
	const named = (f) =>
		`${conf.identifier.split(".").pop()}-${version}-${target}${/(\.app\.tar\.gz|\.[^.]+)$/.exec(f)[0]}`;
	const whole = files.filter((f) => !f.endsWith(".sig"));
	for (const f of whole) copyFileSync(f, join(to, named(f)));
	const part = {
		version,
		notes,
		target,
		file: named(sig.slice(0, -4)),
		size: statSync(sig.slice(0, -4)).size,
		signature: readFileSync(sig, "utf8").trim(),
	};
	writeFileSync(
		join(to, `${target}.json`),
		`${JSON.stringify(part, null, 2)}\n`,
	);
	for (const f of whole)
		console.log(`${named(f)}  ${(statSync(f).size / 1e6).toFixed(1)} MB`);
}

/** `<channel>.json`, as Tauri's updater reads it, with the size of each file. */
function list(from, channel) {
	if (!["stable", "beta"].includes(channel))
		fail("--channel is stable or beta.");
	const version =
		arg("version") ?? read(join(shell, "tauri.conf.json")).version;
	const at = join(out, version);
	if (!existsSync(at)) fail(`Nothing was packaged for ${version}.`);
	const parts = readdirSync(at)
		.filter((f) => /^(darwin|windows|linux)-[a-z0-9_]+\.json$/.test(f))
		.map((f) => read(join(at, f)));
	if (!parts.length) fail(`Nothing was packaged for ${version}.`);
	const made = {
		version,
		notes: parts[0].notes,
		pub_date: new Date().toISOString(),
		platforms: Object.fromEntries(
			parts.map((p) => [
				p.target,
				{ url: `${from}/${p.file}`, signature: p.signature, size: p.size },
			]),
		),
	};
	const file = join(at, `${channel}.json`);
	writeFileSync(file, `${JSON.stringify(made, null, 2)}\n`);
	console.log(`${basename(file)}: ${parts.map((p) => p.target).join(", ")}`);
}
