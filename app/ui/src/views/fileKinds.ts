/** What a file or folder is by its name and place: its icon, and whether it is a test or build output. */
import type { FileKind } from "../kit/fileIcons";

export type Area = "test" | "build" | "excluded";

/** A changed file's letter, as Git says it. */
export const KIND: Record<string, string> = {
  added: "A",
  deleted: "D",
  modified: "M",
  renamed: "R",
  copied: "C",
};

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

/** The first that fits. Names come before endings. */
const KINDS: [RegExp, FileKind][] = [
  [/(Tests?|TestCase|IT|Spec)\.(java|kt|groovy|scala)$/, "test"],
  [TEST_FILE, "test"],
  [/^pom\.xml$|\.pom$|^mvnw(\.cmd)?$|^maven-wrapper/i, "maven"],
  [
    /\.gradle(\.kts)?$|^gradlew(\.bat)?$|^gradle(-wrapper)?\.properties$|\.versions\.toml$/i,
    "gradle",
  ],
  [/^(application|bootstrap)([-.].*)?\.(ya?ml|properties)$/i, "spring"],
  [
    /^(dockerfile|containerfile)|\.dockerfile$|^(docker-)?compose.*\.ya?ml$|^\.dockerignore$/i,
    "docker",
  ],
  [
    /^(\.gitlab-ci\.ya?ml|jenkinsfile.*|azure-pipelines\.ya?ml|\.travis\.yml|bitbucket-pipelines\.yml)$/i,
    "pipeline",
  ],
  [/^\.git(ignore|attributes|modules|keep)$|^codeowners$/i, "git"],
  [/(^|[-.])lock(file)?(\.(json|ya?ml))?$/i, "lock"],
  [/^\.env(\..*)?$|\.(pem|key|crt|cer|p12|pfx|jks|keystore|truststore)$/i, "secret"],
  [/\.java$|\.jav$/i, "java"],
  [/\.kts?$/i, "kotlin"],
  [/\.(json[c5]?|ndjson|har)$/i, "json"],
  [/\.(avsc|avdl|proto|graphqls?|xsd|wsdl|openapi)$/i, "schema"],
  [/\.ya?ml$/i, "yaml"],
  [/\.(properties|toml|ini|conf|cfg|env)$|^\.(editorconfig|.*rc)$/i, "settings"],
  [/\.x?html?$/i, "html"],
  [/\.(css|scss|less)$/i, "css"],
  [/\.([cm]?js|jsx)$/i, "js"],
  [/\.([cm]?ts|tsx)$/i, "ts"],
  [/\.(png|jpe?g|gif|webp|svg|ico|bmp|icns)$/i, "image"],
  [/\.(xml|xslt?|fxml|jrxml|iml)$/i, "xml"],
  [/\.(sql|ddl|dml|db|sqlite3?)$/i, "sql"],
  [/\.(sh|bash|zsh|fish|cmd|bat|ps1)$/i, "shell"],
  [/\.(md|mdx|markdown|adoc|asciidoc|rst)$/i, "markdown"],
  [/\.log(\.\d+)?$/i, "log"],
  [/\.(csv|tsv|xlsx?)$/i, "table"],
  [/\.(jar|war|ear|zip|tar|t?gz|bz2|7z|rar)$/i, "archive"],
  [/\.(class|bin|exe|so|dylib|dll|o)$/i, "binary"],
  [/\.(http|rest)$/i, "http"],
  [
    /\.(groovy|scala|py|rb|go|rs|c|h|cc|cpp|hpp|cs|swift|php|lua|r|pl|dart|vue|tf)$|^makefile$/i,
    "script",
  ],
  [/\.(txt|text|pdf|docx?)$|^(licen[cs]e|notice|authors|changelog|readme)$/i, "text"],
];

export function fileKind(path: string): FileKind {
  const name = path.split(/[\\/]/).pop() ?? path;
  return KINDS.find(([re]) => re.test(name))?.[1] ?? "file";
}

/** What a folder is, by its place: its area comes first, then sources and packages. */
export function folderKind(f: {
  path: string;
  area?: Area;
  source?: boolean;
  package?: boolean;
  project?: boolean;
}): FileKind {
  if (f.area === "excluded") return "excluded";
  if (f.area === "build") return "output";
  if (f.source && f.area !== "test") return "source";
  if (f.area === "test") return "testFolder";
  const name = f.path.split("/").pop() ?? "";
  if (/(^|\/)src\/[\w-]+\/(resources|webapp)$/.test(f.path)) return "resources";
  if (/^\.(git|github|gitlab)$/.test(name)) return "gitFolder";
  if (f.package) return "package";
  return f.project ? "module" : "folder";
}
