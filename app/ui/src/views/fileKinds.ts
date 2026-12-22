/** What a file or folder is by its name and place: its icon, and whether it is a test or build output. */
import type { IconName } from "../kit/icons";

export type Area = "test" | "build" | "excluded";

/** Files that make a folder a project, whose `target` or `build` is made by a tool. */
const PROJECT =
  /^(pom\.xml|(build|settings)\.gradle(\.kts)?|Cargo\.toml|package\.json|pyproject\.toml)$/;
/** The build files of a Java or Kotlin module. */
export const JVM_BUILD = /^(pom\.xml|build\.gradle(\.kts)?)$/;
/** Files that decide which libraries and modules a build has. */
export const BUILD_FILE =
  /^(pom\.xml|(build|settings)\.gradle(\.kts)?|gradle\.properties|libs\.versions\.toml)$/;
const OUTPUT = /^(target|build|out|dist)$/;
const TESTS = /^(tests?|__tests__|e2e|it)$/i;
const TEST_FILE = /[._](test|spec)\.[cm]?[jt]sx?$/;

/**
 * The area of an entry inside `dir`. What is inside an area belongs to it, so
 * the area of the folder above comes in and goes on.
 */
export function areaOf(
  above: Area | undefined,
  dir: string,
  name: string,
  isDir: boolean,
  siblings: readonly { name: string }[],
): Area | undefined {
  if (above) return above;
  if (!isDir) return TEST_FILE.test(name) ? "test" : undefined;
  const project = () => siblings.some((s) => PROJECT.test(s.name));
  if (OUTPUT.test(name) && project()) return "build";
  // Source sets: src/test, src/integrationTest, src/testFixtures.
  if (/(^|\/)src$/.test(dir)) return /test/i.test(name) ? "test" : undefined;
  if (name === "__tests__" || (TESTS.test(name) && project())) return "test";
  return undefined;
}

/** Source folders of a build: `src/main/java`. */
export const isSourceFolder = (path: string) => /(^|\/)src\/[\w-]+\/(java|kotlin)$/.test(path);

const ICONS: [RegExp, IconName][] = [
  [/\.(java|kt|kts|groovy|scala)$/i, "class"],
  [/^(mvnw|gradlew)$|\.(sh|bash|zsh|cmd|bat|ps1)$/i, "terminal"],
  [/\.(properties|ya?ml|toml|ini|conf|cfg|env)$|^\.(editorconfig|env.*)$/i, "settings"],
  [/\.(sql|db)$/i, "database"],
  [/\.(xml|html?|json|avsc)$/i, "markup"],
  [/^(dockerfile|containerfile)|^(docker-)?compose.*\.ya?ml$/i, "server"],
  [/^\.git(ignore|attributes|modules)$/, "branch"],
  [/\.(md|adoc|txt|log|csv)$/i, "list"],
];

export function iconOf(name: string, dir: boolean): IconName {
  if (dir) return "folder";
  if (/^(docker-)?compose.*\.ya?ml$/i.test(name)) return "server";
  if (/\.gradle(\.kts)?$/i.test(name)) return "settings";
  return ICONS.find(([re]) => re.test(name))?.[1] ?? "file";
}
