//! The tools of the IDE that agents get over MCP (ADR-0101): their names,
//! words, parameters and what each needs of the person. What they do is in
//! `does`, who may use them when in `serve`.

use serde_json::{Map, Value, json};

/// What a tool needs of the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Need {
    /// Nothing: it reads the code, or what the IDE knows of the project.
    Free,
    /// It reads a connected system.
    Look,
    /// It starts or changes something.
    Act,
    /// It cannot be taken back, or changes production: asked each time.
    Always,
}

/// Tools that are switched together, by `ai.tools.<key>`.
#[derive(Debug)]
pub(crate) struct Group {
    pub(crate) key: &'static str,
    pub(crate) title: &'static str,
    pub(crate) about: &'static str,
}

const fn group(key: &'static str, title: &'static str, about: &'static str) -> Group {
    Group { key, title, about }
}

/// All groups, in the order of Settings.
pub(crate) const GROUPS: &[Group] = &[
    group(
        "code",
        "Code",
        "Search, symbols, usages and problems, from the index and the language servers",
    ),
    group(
        "git",
        "Git",
        "Look at everything of a repository and at the local history of files; change it by plans you agree to",
    ),
    group(
        "pulls",
        "Pull requests",
        "Read and review them with your sign-in; you see what is sent before it is",
    ),
    group(
        "run",
        "Run",
        "Start and stop your applications, read their logs",
    ),
    group(
        "debug",
        "Debugger",
        "Look at a stopped program, step, evaluate",
    ),
    group(
        "test",
        "Tests and build",
        "Find and run tests, read the build",
    ),
    group(
        "project",
        "Projects",
        "Run Maven goals and Gradle tasks; read and change the JDK, the Java level, profiles and run settings",
    ),
    group(
        "spring",
        "Spring",
        "Beans, endpoints, profiles, properties and entities",
    ),
    group(
        "terminal",
        "Terminals",
        "Read the terminals you lent to a session; type a command in one, or in a new one",
    ),
    group("requests", "Requests", "Send HTTP requests"),
    group("kafka", "Kafka", "Topics, groups and messages; send one"),
    group(
        "containers",
        "Containers",
        "State and logs; start, stop and restart",
    ),
    group("database", "Databases", "Tables and queries; change rows"),
    group(
        "kubernetes",
        "Kubernetes",
        "Workloads, events, logs and settings of your clusters, only to read; connect to one and sign in",
    ),
    group("history", "History", "What was done in the IDE, by whom"),
    group(
        PANELS,
        "Panels",
        "Show an answer as a small screen: tables, charts, states, buttons",
    ),
    group(
        SKILLS,
        "Skills",
        "Read the skills of your projects and your own; without it agents know only their own",
    ),
    group(
        MEMORY,
        "Memory",
        "Keep notes of what you told an agent, for all agents; find, change and forget them",
    ),
    group(
        TEAM,
        "Swarm",
        "Lead other agents, in a session where you switch it on; you agree to each plan",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Number,
    Yes,
    /// A list of texts.
    List,
    /// Names with texts.
    Names,
    /// The parts of a plan for a swarm.
    Parts,
    /// Files with their texts.
    Files,
    /// What Git is to do, one after the other.
    Steps,
    /// The parts of a panel.
    Panel,
}

/// A parameter.
#[derive(Debug)]
pub(crate) struct Arg {
    pub(crate) name: &'static str,
    pub(crate) kind: Kind,
    pub(crate) must: bool,
    pub(crate) about: &'static str,
    /// The only values it can have.
    pub(crate) one_of: &'static [&'static str],
}

/// A tool.
#[derive(Debug)]
pub(crate) struct Tool {
    pub(crate) name: &'static str,
    pub(crate) group: &'static str,
    pub(crate) need: Need,
    /// Short, as the person reads it: "Search text".
    pub(crate) title: &'static str,
    /// For the agent.
    pub(crate) about: &'static str,
    pub(crate) args: &'static [Arg],
    /// The parameter that names the connection it goes to.
    pub(crate) at: &'static str,
}

const fn must(name: &'static str, about: &'static str) -> Arg {
    arg(name, Kind::Text, true, about, &[])
}
const fn may(name: &'static str, about: &'static str) -> Arg {
    arg(name, Kind::Text, false, about, &[])
}
const fn number(name: &'static str, about: &'static str) -> Arg {
    arg(name, Kind::Number, false, about, &[])
}
const fn yes(name: &'static str, about: &'static str) -> Arg {
    arg(name, Kind::Yes, false, about, &[])
}
const fn list(name: &'static str, about: &'static str) -> Arg {
    arg(name, Kind::List, false, about, &[])
}
const fn pick(
    name: &'static str,
    must: bool,
    about: &'static str,
    one_of: &'static [&'static str],
) -> Arg {
    arg(name, Kind::Text, must, about, one_of)
}
const fn arg(
    name: &'static str,
    kind: Kind,
    must: bool,
    about: &'static str,
    one_of: &'static [&'static str],
) -> Arg {
    Arg {
        name,
        kind,
        must,
        about,
        one_of,
    }
}
const PROJECT: Arg = may(
    "project",
    "Folder of the project, by name or path. Default: the first of the session",
);
const LIMIT: Arg = number("limit", "Most entries");
const FILE: Arg = must("file", "Path in the project, or absolute");
const CLUSTER: Arg = must("cluster", "Name of the connection");
const NAMESPACE: Arg = may("namespace", "Default: the one of the connection; * for all");
const DATABASE: Arg = must("database", "Name of the connection, from `databases`");

const fn tool(
    name: &'static str,
    group: &'static str,
    need: Need,
    title: &'static str,
    about: &'static str,
    args: &'static [Arg],
) -> Tool {
    Tool {
        name,
        group,
        need,
        title,
        about,
        args,
        at: "",
    }
}
const fn on(at: &'static str, mut t: Tool) -> Tool {
    t.at = at;
    t
}

use crate::memory::GROUP as MEMORY;
use crate::panels::GROUP as PANELS;
use crate::skills::GROUP as SKILLS;
use Need::{Act, Always, Free, Look};

/// The group of those who lead others (ADR-0115).
pub(crate) const TEAM: &str = "swarm";

/// All tools.
pub(crate) const TOOLS: &[Tool] = &[
    // --- code
    tool(
        "projects",
        "code",
        Free,
        "List projects",
        "The project folders of this session, with build tool, branch and modules. Start here when there are several.",
        &[],
    ),
    tool(
        "search_text",
        "code",
        Free,
        "Search text",
        "Search the text of all files of the session's projects in the index: much faster than grep, ignores build output.",
        &[
            must("text", "What to look for"),
            yes("regex", "`text` is a regular expression"),
            yes("case", "Upper and lower case differ"),
            yes("word", "Whole words only"),
            list("files", "Only files like these: src/**/*.java"),
            may(
                "project",
                "Only this one; also another repository that `git_look` names",
            ),
            LIMIT,
        ],
    ),
    tool(
        "find_files",
        "code",
        Free,
        "Find files",
        "Find files by a part of their name or path, also by the first letters of its words.",
        &[must("name", "Part of the name"), LIMIT],
    ),
    tool(
        "find_symbol",
        "code",
        Free,
        "Find symbols",
        "Find classes, methods, functions and fields by name, in all languages of the projects.",
        &[must("name", "Name or a part of it"), LIMIT],
    ),
    tool(
        "outline",
        "code",
        Free,
        "Outline of a file",
        "Classes, methods and fields of a file with their lines, without its text.",
        &[FILE, PROJECT],
    ),
    tool(
        "symbol",
        "code",
        Free,
        "Look up a symbol",
        "Ask the language server (Java, Kotlin) about a class, method or field: where it is defined, every use, what implements or overrides it, what it extends or overrides itself, who calls it, what it calls, or its type and documentation. Exact, unlike a text search, and without reading files. The name is enough. The server is started when it is needed, so the first answer can take a while.",
        &[
            must(
                "name",
                "Its name, such as OrderService or OrderService.save",
            ),
            may(
                "file",
                "Where the name stands, when there are several of it",
            ),
            number("line", "Line in that file, from 1"),
            pick(
                "what",
                true,
                "What to find out",
                &[
                    "definition",
                    "uses",
                    "implementations",
                    "parents",
                    "callers",
                    "calls",
                    "about",
                ],
            ),
            PROJECT,
            LIMIT,
        ],
    ),
    tool(
        "problems",
        "code",
        Free,
        "Problems of a file",
        "Errors and warnings of the compiler in a Java or Kotlin file, as the editor shows them. Use it after a change: no build is needed. Not for other kinds of files.",
        &[FILE, PROJECT],
    ),
    // --- git
    tool(
        "git_status",
        "git",
        Free,
        "Git status",
        "Branch, ahead and behind, and the changed files.",
        &[PROJECT],
    ),
    tool(
        "git_diff",
        "git",
        Free,
        "Git changes",
        "What changed: uncommitted, staged, or between two revisions.",
        &[
            may("file", "Only this file"),
            yes("staged", "What is staged"),
            may("from", "Revision to compare from"),
            may("to", "Revision to compare to"),
            PROJECT,
        ],
    ),
    tool(
        "git_log",
        "git",
        Free,
        "Git history",
        "Commits, newest first.",
        &[
            may("file", "Only commits that changed this file"),
            may("text", "In the message"),
            may("changed", "Commits that added or removed this text"),
            may("author", "Name or address"),
            may("since", "Date, such as 2026-01-31"),
            may("rev", "From this branch or commit"),
            LIMIT,
            PROJECT,
        ],
    ),
    tool(
        "git_show",
        "git",
        Free,
        "Show a commit",
        "A commit with its message and changes.",
        &[must("commit", "Commit, branch or tag"), PROJECT],
    ),
    tool(
        "git_blame",
        "git",
        Free,
        "Who changed lines",
        "Commit, author and date of each line of a file.",
        &[
            FILE,
            number("from", "First line"),
            number("to", "Last line"),
            PROJECT,
        ],
    ),
    tool(
        "git_look",
        "git",
        Free,
        "Look into Git",
        "Everything else about a repository. `repositories`: those of this session, other worktrees and repositories that belong to them. `aside`: stashes and shelves. `undo`: what was done here and can be taken back. `holds`: branches and tags with `commit`. `file`: a file as `commit` has it, or as it lies in another worktree. `rebase`: which files would clash on `commit`. `rules`: for commit messages, and the identity.",
        &[
            pick(
                "what",
                true,
                "What to look at",
                &[
                    "repositories",
                    "state",
                    "branches",
                    "aside",
                    "tags",
                    "worktrees",
                    "undo",
                    "reflog",
                    "conflicts",
                    "holds",
                    "file",
                    "rebase",
                    "rules",
                    "submodules",
                ],
            ),
            may("commit", "Commit, branch or tag"),
            may("file", "Path in the repository"),
            LIMIT,
            PROJECT,
        ],
    ),
    tool(
        "local_history",
        "git",
        Free,
        "Look into the local history",
        "Versions of files the IDE keeps by itself, also of what was never committed or was deleted. `versions` of a file or folder, `deleted` files, the text of a `version`, or its `change` to the one before.",
        &[
            pick(
                "what",
                true,
                "What to look at",
                &["versions", "deleted", "version", "change"],
            ),
            may("file", "File or folder; default: the whole project"),
            number("id", "Number of a version"),
            LIMIT,
            PROJECT,
        ],
    ),
    tool(
        "local_history_restore",
        "git",
        Act,
        "Bring a version back",
        "Writes a version of the local history into its file. What the file has now is kept there too.",
        &[
            FILE,
            arg("id", Kind::Number, true, "Number of the version", &[]),
            PROJECT,
        ],
    ),
    tool(
        "git_plan",
        "git",
        Always,
        "Do it with Git",
        "Every change of history, branches, tags, stashes, shelves and worktrees, and what goes to a server. The person sees all steps with their commands and says yes once; then they run, and stop where files clash. Give all steps of one task together. After a stop: do continue, skip or abort. The skill `git` says when to take what.",
        &[
            pick(
                "do",
                false,
                "Default: run. The others go on with what has stopped",
                &["run", "continue", "skip", "abort"],
            ),
            arg("steps", Kind::Steps, false, "In their order", &[]),
            PROJECT,
        ],
    ),
    tool(
        "git_solve",
        "git",
        Act,
        "Settle a conflict",
        "Settles one file that clashes: `solved` takes it as you have edited it, the others take one side whole; `reopen` brings the conflict back.",
        &[
            FILE,
            pick(
                "how",
                true,
                "How",
                &["solved", "ours", "theirs", "base", "reopen"],
            ),
            PROJECT,
        ],
    ),
    tool(
        "git_bisect",
        "git",
        Act,
        "Find the commit that broke it",
        "Searches by halves: start with a good and a bad commit, test what is checked out, say good, bad or skip, until it names the commit; then stop.",
        &[
            pick(
                "how",
                true,
                "How",
                &["start", "good", "bad", "skip", "stop"],
            ),
            may("good", "To start: a commit where it worked"),
            may("bad", "To start: one where it does not; default: HEAD"),
            PROJECT,
        ],
    ),
    tool(
        "git_commit",
        "git",
        Act,
        "Commit",
        "Commit changes with the person's own identity and the rules of the project for messages.",
        &[
            must("message", "The message"),
            list("files", "Files to commit; default: what is staged"),
            PROJECT,
        ],
    ),
    tool(
        "git_push",
        "git",
        Always,
        "Push",
        "Push the current branch to its remote. Never by force.",
        &[PROJECT],
    ),
    // --- pull requests
    tool(
        "pull_requests",
        "pulls",
        Look,
        "Read pull requests",
        "Open pull requests of a project; with `number`, one with its text, checks and comments.",
        &[
            number("number", "Only this one, in full"),
            yes(
                "changes",
                "Its changed lines, to review them; with `file` of one",
            ),
            may("file", "Only this file"),
            PROJECT,
        ],
    ),
    tool(
        "pull_request_note",
        "pulls",
        Act,
        "Write a part of a review",
        "Puts a comment on lines, a reply or the summary into the person's review of a pull request. It waits in the IDE, nothing is sent.",
        &[
            arg("number", Kind::Number, true, "The pull request", &[]),
            pick("kind", true, "Kind", &["comment", "reply", "summary"]),
            must("text", "The words"),
            may("file", "Comment: the file"),
            number("line", "Comment: its line in the new text"),
            number("to", "Comment: the last line, when there are several"),
            yes("old", "Comment: the lines are of the text before"),
            may("suggestion", "Comment: what these lines should be"),
            may("thread", "Reply: id of the thread"),
            PROJECT,
        ],
    ),
    tool(
        "pull_request_act",
        "pulls",
        Always,
        "Act on a pull request",
        "What others see. `open` one for the pushed branch, send the `review` that waits, `merge` or `merge_later` (once the rules allow it), `update` it with its base, `rerun` failed checks, and so on. The person sees every word first.",
        &[
            pick(
                "do",
                true,
                "What",
                &[
                    "open",
                    "review",
                    "merge",
                    "merge_later",
                    "ready",
                    "draft",
                    "close",
                    "reopen",
                    "update",
                    "rerun",
                    "resolve",
                    "unresolve",
                ],
            ),
            number("number", "The pull request, except for `open`"),
            may("title", "Open, merge: the title"),
            may("text", "Open, merge: the text"),
            may("base", "Open: the branch it goes into"),
            yes("draft", "Open: as a draft"),
            list("reviewers", "Open: sign-in names"),
            list("labels", "Open: names of labels"),
            pick(
                "verdict",
                false,
                "Review: default comment",
                &["comment", "approve", "request_changes"],
            ),
            pick(
                "how",
                false,
                "Merge: default as usual there",
                &["merge", "squash", "rebase"],
            ),
            yes("delete_branch", "Merge: delete the branch on the server"),
            number("run", "Rerun: the run of the checks"),
            may("thread", "Resolve: id of the thread"),
            PROJECT,
        ],
    ),
    // --- run
    tool(
        "runs",
        "run",
        Free,
        "List runs",
        "The run settings of the projects (applications, their main class) and which of them run, with port and state, also those started in a terminal.",
        &[],
    ),
    tool(
        "run_start",
        "run",
        Act,
        "Start",
        "Start an application by the name of its run setting and wait until it is ready. The way to start a service of the project: the person sees it with its output, port and Stop in the IDE. Builds what it needs.",
        &[
            must("name", "Name from `runs`"),
            yes("debug", "With the debugger"),
        ],
    ),
    tool(
        "run_stop",
        "run",
        Act,
        "Stop",
        "Stop an application that runs.",
        &[must("name", "Name from `runs`")],
    ),
    tool(
        "terminals",
        "terminal",
        Free,
        "List terminals",
        "Terminals attached to this session: number, title and whether something runs in it.",
        &[],
    ),
    tool(
        "terminal_read",
        "terminal",
        Free,
        "Read a terminal",
        "The newest output of a terminal attached to this session, as plain text.",
        &[
            number(
                "terminal",
                "Number from `terminals`; not needed when there is one",
            ),
            yes("new", "Only what came since you read it last"),
            yes("errors", "Only errors with their traces"),
            may("text", "Only lines with this text"),
            number(
                "wait_seconds",
                "Wait up to this long, at most 120, for what runs in it to end",
            ),
            LIMIT,
        ],
    ),
    tool(
        "terminal_run",
        "terminal",
        Always,
        "Type a command",
        "Types a command into a terminal that the person sees and can stop, with Enter, and answers with its output: one they lent to this session, or a new one where there is none. For servers and watchers that go on running, and for what the person wants to see. An application of the project is started with `run_start` where `runs` has it, also when they want to see it: its output shows in the IDE. Here only when they ask for a terminal or it has no run setting. Use your own shell for everything else.",
        &[
            must("command", "The command"),
            number(
                "terminal",
                "Number from `terminals`; not needed when there is one",
            ),
            yes(
                "new",
                "In a new terminal, where something runs in the others",
            ),
            number(
                "wait_seconds",
                "Wait up to this long, at most 120, for its end. Default: 30",
            ),
        ],
    ),
    tool(
        "log_attach",
        "run",
        Free,
        "Attach a log",
        "Finds an application that runs from the IDE, in Run, in Debug or in a terminal, and attaches its log to this session, so that you can read it again and again with `run_logs` or `terminal_read`. Use it when the user speaks of the running application, its output or its errors and no log is attached; never ask them to paste a log.",
        &[may(
            "what",
            "Its name, main class, module, port or a part of its command. Not needed when only one runs",
        )],
    ),
    tool(
        "run_logs",
        "run",
        Free,
        "Read logs",
        "Log lines of an application that was started in the IDE, run or debugged: the newest, or only what is new since you looked last. Ask for errors or a word first, not for everything.",
        &[
            may(
                "name",
                "Name from `runs`; not needed when one is attached to this session",
            ),
            yes("new", "Only what came since you read it last"),
            may("text", "Only lines with this text"),
            pick(
                "level",
                false,
                "Only this level and worse",
                &["error", "warn", "info", "debug"],
            ),
            LIMIT,
        ],
    ),
    tool(
        "run_actuator",
        "run",
        Look,
        "Ask a running application",
        "What a running Spring Boot application says of itself over Actuator.",
        &[
            must("name", "Name from `runs`"),
            pick(
                "part",
                true,
                "Which part",
                &[
                    "health",
                    "info",
                    "metrics",
                    "mappings",
                    "beans",
                    "conditions",
                    "loggers",
                    "scheduledtasks",
                    "flyway",
                    "liquibase",
                ],
            ),
            may("text", "Only entries with this text"),
        ],
    ),
    // --- debugger
    tool(
        "debug_state",
        "debug",
        Look,
        "Look into the debugger",
        "Debug sessions; for the thread that is stopped the stack and the variables of its first frame.",
        &[
            may("session", "Default: the only one"),
            number("frame", "Variables of this frame of the stack, from 0"),
        ],
    ),
    tool(
        "debug_break",
        "debug",
        Act,
        "Set a breakpoint",
        "Add a breakpoint to a running debug session, beside those of the person. Start the application with run_start and debug first.",
        &[
            FILE,
            arg("line", Kind::Number, true, "Line, from 1", &[]),
            may("condition", "Stop only when this is true"),
            may("log", "Do not stop, log this: total is {total}"),
            yes("remove", "Take the breakpoint away"),
            may("session", "Default: the only one"),
            PROJECT,
        ],
    ),
    tool(
        "debug_step",
        "debug",
        Act,
        "Step",
        "Move the stopped program on, then tell where it stopped next.",
        &[
            pick(
                "how",
                true,
                "How far",
                &["continue", "over", "into", "out", "pause"],
            ),
            may("session", "Default: the only one"),
        ],
    ),
    tool(
        "debug_evaluate",
        "debug",
        Act,
        "Evaluate",
        "Evaluate an expression in the first frame of the stopped thread.",
        &[
            must("expression", "Java or Kotlin, as in the code there"),
            may("session", "Default: the only one"),
        ],
    ),
    // --- tests and build
    tool(
        "tests",
        "test",
        Free,
        "List tests",
        "Test classes and methods of a project (JUnit, Kotest, TestNG).",
        &[
            may("file", "Only of this file"),
            may("text", "Only with this in the name"),
            PROJECT,
        ],
    ),
    tool(
        "test_run",
        "test",
        Act,
        "Run tests",
        "Run tests with the project's build tool and wait for the result: only the failures are told in full. The person sees them in the test view.",
        &[
            list(
                "tests",
                "com.shop.PriceTest or com.shop.PriceTest#rounds; default: all",
            ),
            may("module", "Module of the build they are in"),
            PROJECT,
        ],
    ),
    tool(
        "build",
        "test",
        Free,
        "Read the build",
        "Modules, dependencies and source folders of a Maven or Gradle project.",
        &[
            may("module", "Only this module"),
            may("text", "Only dependencies with this in the name"),
            PROJECT,
        ],
    ),
    // --- project
    tool(
        "build_run",
        "project",
        Act,
        "Run a build",
        "Runs goals of Maven or tasks of Gradle in a project and waits for the end, with the project's wrapper, JDK and settings. In place of `mvn` and `gradle` in a shell: the person sees it in the Run window, and only what matters is told. For tests, `test_run`.",
        &[
            arg(
                "goals",
                Kind::List,
                true,
                "As one would type them: [\"clean\", \"install\", \"-DskipTests\"] or [\"build\"]",
                &[],
            ),
            may("module", "Only this module"),
            yes("output", "Much of the output, too, when it succeeds"),
            PROJECT,
        ],
    ),
    tool(
        "project_setup",
        "project",
        Free,
        "Read the project's setup",
        "How a Java or Kotlin project is set up: JDK, Java level with the line that says it, modules, source folders, installed JDKs and why loading failed last. `goals`: what its build offers. `dependencies`: the resolved tree, with the versions that lost.",
        &[
            pick(
                "part",
                false,
                "Default: setup",
                &["setup", "goals", "dependencies"],
            ),
            may("module", "Only this module"),
            may(
                "text",
                "Dependencies: only the ways to what has this in its name",
            ),
            PROJECT,
        ],
    ),
    tool(
        "project_change",
        "project",
        Act,
        "Change the project's setup",
        "Chooses the JDK of a project, writes another Java level or one more source folder into its build file, switches Maven profiles, or loads the libraries again after its build files changed.",
        &[
            may(
                "jdk",
                "A major version such as 21, the folder of a JDK, or `fits`",
            ),
            number("level", "Java level, such as 21"),
            may("folder", "Folder to add, from the module's folder"),
            pick(
                "folder_kind",
                false,
                "What it holds. Default: main",
                &["main", "test", "resources", "test_resources"],
            ),
            may("module", "Of the level or folder. Default: the root"),
            list(
                "profiles",
                "Maven profiles that are on from now; !name is off",
            ),
            yes("load", "Load the libraries again"),
            PROJECT,
        ],
    ),
    tool(
        "jdk_install",
        "project",
        Always,
        "Download a JDK",
        "Downloads an Eclipse Temurin JDK for the IDE, when none that is installed fits.",
        &[arg(
            "version",
            Kind::Number,
            true,
            "Major version, such as 21",
            &[],
        )],
    ),
    tool(
        "run_setting",
        "project",
        Free,
        "Read a run setting",
        "All of a run setting. Without a name: the classes of the project that can be started, and its Spring profiles.",
        &[may("name", "Name from `runs`"), PROJECT],
    ),
    tool(
        "run_setting_write",
        "project",
        Act,
        "Write a run setting",
        "Makes a run setting, or changes one: only what you name changes. The person finds it in the list of run settings; `run_start` starts it.",
        &[
            must(
                "name",
                "Its name: letters, digits, dots, hyphens, underscores, blanks",
            ),
            pick(
                "kind",
                false,
                "Default: main",
                &["main", "spring_boot", "kafka_streams", "tests", "build"],
            ),
            may("main", "Main class, or the class of the tests"),
            may("module", "Module of the build it is in"),
            list("args", "Program arguments"),
            list("vm_args", "Options of the JVM"),
            arg(
                "env",
                Kind::Names,
                false,
                "Environment variables; an empty value takes one away. Never secrets",
                &[],
            ),
            arg(
                "props",
                Kind::Names,
                false,
                "System properties, such as spring.profiles.active",
                &[],
            ),
            list("goals", "Of a build: goals or tasks"),
            list(
                "before",
                "Goals or tasks to run first, each step as one line; `$ program` runs another program",
            ),
            list("depends_on", "Names of run settings that are started first"),
            may("jdk", "newest, repo, or a major version"),
            may("cwd", "Folder it runs in, from the project"),
            may("folder", "Folder in the list"),
            yes("remove", "Delete it"),
            PROJECT,
        ],
    ),
    // --- spring
    tool(
        "spring",
        "spring",
        Free,
        "Read the Spring application",
        "What a Spring application is made of, read from its code: beans, endpoints and clients, profiles and configuration files.",
        &[
            pick(
                "part",
                false,
                "Default: a summary",
                &["summary", "beans", "endpoints", "configs"],
            ),
            may("text", "Only entries with this text"),
            LIMIT,
            PROJECT,
        ],
    ),
    tool(
        "spring_links",
        "spring",
        Free,
        "How a class is wired",
        "How Spring wires a class: where its bean is injected, which bean comes into its fields and constructor, its endpoints, messages, queries and entity. Read from the code, no server is started.",
        &[
            may("name", "The class; or give `file`"),
            may("file", "Path in the project, or absolute"),
            LIMIT,
            PROJECT,
        ],
    ),
    tool(
        "spring_values",
        "spring",
        Free,
        "Read properties",
        "Configuration properties in application.yml and .properties files, per profile. Secrets are left out.",
        &[may("key", "Only keys with this text"), PROJECT],
    ),
    tool(
        "spring_problems",
        "spring",
        Free,
        "Problems of Spring",
        "Missing or doubled beans, properties without a value, wrong mappings.",
        &[PROJECT],
    ),
    tool(
        "spring_callers",
        "spring",
        Free,
        "Who calls an endpoint",
        "Where an HTTP endpoint is served and called, across all projects of the session.",
        &[
            must("method", "GET, POST, …"),
            must("path", "Path, such as /orders/{id}"),
        ],
    ),
    tool(
        "spring_entities",
        "spring",
        Free,
        "List entities",
        "JPA entities with their tables.",
        &[PROJECT],
    ),
    // --- requests
    tool(
        "requests",
        "requests",
        Free,
        "List requests",
        "HTTP requests that the person kept, and the names of the environments. Secrets are left out.",
        &[PROJECT],
    ),
    on(
        "url",
        tool(
            "request_send",
            "requests",
            Look,
            "Send a request",
            "Send an HTTP request and get status, headers and body. For an application that runs in the IDE give `run` and only the path as url.",
            &[
                pick(
                    "method",
                    false,
                    "Default: GET",
                    &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"],
                ),
                must("url", "Address, or a path with `run`"),
                may("run", "Name of a running application, from `runs`"),
                arg("headers", Kind::Names, false, "Headers", &[]),
                may("body", "Body, as text or JSON"),
                may("environment", "Fills {{names}} from this environment"),
                PROJECT,
            ],
        ),
    ),
    // --- kafka
    tool(
        "kafka_clusters",
        "kafka",
        Free,
        "List Kafka clusters",
        "The Kafka connections of the person, by name.",
        &[],
    ),
    on(
        "cluster",
        tool(
            "kafka_topics",
            "kafka",
            Look,
            "Read Kafka topics",
            "Topics of a cluster; with `topic`, one with partitions, offsets and settings.",
            &[
                CLUSTER,
                may("topic", "Only this one, in full"),
                may("text", "Only topics with this in the name"),
            ],
        ),
    ),
    on(
        "cluster",
        tool(
            "kafka_groups",
            "kafka",
            Look,
            "Read consumer groups",
            "Consumer groups of a cluster; with `group`, its lag for each partition.",
            &[CLUSTER, may("group", "Only this one, with its lag")],
        ),
    ),
    on(
        "cluster",
        tool(
            "kafka_messages",
            "kafka",
            Look,
            "Read messages",
            "Read messages of a topic without moving any group. Decodes JSON, Avro and Protobuf with the schema registry.",
            &[
                CLUSTER,
                must("topic", "Topic"),
                pick("from", false, "Default: latest", &["latest", "beginning"]),
                may("text", "Only with this in key, value or headers"),
                may("key", "Only with this key"),
                number("limit", "Most messages. Default: 10"),
            ],
        ),
    ),
    on(
        "cluster",
        tool(
            "kafka_send",
            "kafka",
            Act,
            "Send a message",
            "Send one message to a topic. The connection must allow writing.",
            &[
                CLUSTER,
                must("topic", "Topic"),
                may("key", "Key"),
                must("value", "Value, as text or JSON"),
                arg("headers", Kind::Names, false, "Headers", &[]),
            ],
        ),
    ),
    tool(
        "kafka_links",
        "kafka",
        Free,
        "Who uses topics",
        "Which code of the session's projects sends to and listens on which topic.",
        &[may("topic", "Only this topic")],
    ),
    // --- containers
    tool(
        "containers",
        "containers",
        Look,
        "Read containers",
        "Containers on this computer with image, state and ports; with `name`, one in full.",
        &[
            may("name", "Only this one, in full"),
            yes("all", "Also those that do not run"),
        ],
    ),
    tool(
        "container_logs",
        "containers",
        Look,
        "Read container logs",
        "Newest log lines of a container.",
        &[
            must("name", "Name or id"),
            may("text", "Only lines with this text"),
            number("limit", "Most lines. Default: 200"),
        ],
    ),
    tool(
        "container_do",
        "containers",
        Act,
        "Change a container",
        "Start, stop or restart a container.",
        &[
            must("name", "Name or id"),
            pick("do", true, "What", &["start", "stop", "restart"]),
        ],
    ),
    // --- databases
    tool(
        "databases",
        "database",
        Free,
        "List databases",
        "The database connections of the person and of the projects, by name.",
        &[],
    ),
    on(
        "database",
        tool(
            "database_tables",
            "database",
            Look,
            "Read tables",
            "Tables of a database; with `table`, its columns, keys and indexes.",
            &[
                DATABASE,
                may("table", "Only this one, in full; schema.table"),
                may("text", "Only tables with this in the name"),
            ],
        ),
    ),
    on(
        "database",
        tool(
            "database_query",
            "database",
            Look,
            "Query a database",
            "Run one query that only reads. Give a limit in the SQL where it matters.",
            &[
                DATABASE,
                must("sql", "One statement: select, with, explain, show"),
                number("limit", "Most rows. Default: 50"),
            ],
        ),
    ),
    on(
        "database",
        tool(
            "database_change",
            "database",
            Always,
            "Change a database",
            "Run statements that change data or tables, in one transaction. The connection must allow writing.",
            &[
                DATABASE,
                arg("sql", Kind::List, true, "The statements, in order", &[]),
            ],
        ),
    ),
    // --- kubernetes
    tool(
        "kube_clusters",
        "kubernetes",
        Free,
        "List clusters",
        "The Kubernetes connections of the person. Give the name of one to the other kube tools.",
        &[],
    ),
    tool(
        "kube_connect",
        "kubernetes",
        Always,
        "Connect to a cluster",
        "Adds a connection to a cluster for the person and tries it. Give the `command` that fetches its kubeconfig, a `file`, or neither to look into the usual kubeconfig. Without `context` it lists those there are, when there are several. Never with a password or token.",
        &[
            may(
                "command",
                "Such as gcloud container clusters get-credentials shop --region R --project P",
            ),
            may("file", "Whole path of a kubeconfig"),
            may(
                "found",
                "What an earlier call gave for it, in place of the command",
            ),
            may("context", "Which context of the file"),
            may(
                "name",
                "Name for the connection. Default: that of the cluster",
            ),
            may("namespace", "Looked at first; * for all"),
            yes(
                "production",
                "It is production: what changes it is asked each time",
            ),
        ],
    ),
    on(
        "cluster",
        tool(
            "kube_test",
            "kubernetes",
            Look,
            "Try a connection",
            "Whether a cluster answers and the person is signed in.",
            &[CLUSTER],
        ),
    ),
    on(
        "cluster",
        tool(
            "kube_sign_in",
            "kubernetes",
            Act,
            "Sign in to a cluster",
            "Opens the sign-in in a terminal that the person sees, waits until they have signed in and tries the cluster again. Use it when a cluster says that the sign-in has run out. Without `command` it finds out what signs in.",
            &[
                may(
                    "cluster",
                    "Connection from `kube_clusters`; none before there is one",
                ),
                may(
                    "command",
                    "Only a sign-in: gcloud auth login, aws sso login, az login, …",
                ),
                number("terminal", "Number from `terminals`; not needed"),
                yes(
                    "new",
                    "In a new terminal, where something runs in the others",
                ),
            ],
        ),
    ),
    on(
        "cluster",
        tool(
            "kube_forward",
            "kubernetes",
            Act,
            "Forward a port",
            "Makes a port of a pod, service or deployment reachable on this computer.",
            &[
                CLUSTER,
                NAMESPACE,
                must("kind", "Pod, Service or Deployment"),
                must("name", "Its name"),
                arg("port", Kind::Number, true, "Port there", &[]),
                number("local", "Port here. Default: a free one"),
            ],
        ),
    ),
    on(
        "cluster",
        tool(
            "kube_overview",
            "kubernetes",
            Look,
            "Read workloads",
            "Workloads and pods of a cluster: state, image, restarts and why a pod does not run. Start here when something is broken.",
            &[
                CLUSTER,
                NAMESPACE,
                may("text", "Only with this in the name"),
                yes("namespaces", "Only list the namespaces"),
            ],
        ),
    ),
    on(
        "cluster",
        tool(
            "kube_things",
            "kubernetes",
            Look,
            "Read what is in a cluster",
            "Events, network (services, ingresses, policies), config (names of config maps and secrets) or limits (quotas, autoscalers).",
            &[
                CLUSTER,
                NAMESPACE,
                pick(
                    "part",
                    true,
                    "Which",
                    &["events", "network", "config", "limits"],
                ),
                may("text", "Only with this text"),
                LIMIT,
            ],
        ),
    ),
    on(
        "cluster",
        tool(
            "kube_describe",
            "kubernetes",
            Look,
            "Describe a thing",
            "One thing of a cluster: as `describe` or `yaml`, the `data` of a config map, or the `network` or `limits` around a pod or workload. Values of secrets are never shown.",
            &[
                CLUSTER,
                NAMESPACE,
                must("kind", "Pod, Deployment, Service, ConfigMap, …"),
                must("name", "Its name"),
                pick(
                    "what",
                    false,
                    "Default: describe",
                    &["describe", "yaml", "data", "network", "limits"],
                ),
            ],
        ),
    ),
    on(
        "cluster",
        tool(
            "kube_usage",
            "kubernetes",
            Look,
            "Read CPU and memory",
            "CPU and memory of pods: now, against requests and limits, and over the last half hour with peaks; also how containers ended last (OOMKilled) and, with `name`, their events. In place of `kubectl top`. Pods that are gone are told, too.",
            &[
                CLUSTER,
                NAMESPACE,
                may("name", "Pod or workload, or part of the name"),
                number("minutes", "How far back. Default: 30"),
                may(
                    "prometheus",
                    "Only if it is not found by itself: namespace/service:port",
                ),
            ],
        ),
    ),
    on(
        "cluster",
        tool(
            "kube_logs",
            "kubernetes",
            Look,
            "Read pod logs",
            "Newest log lines of a pod, or of all pods that a selector fits.",
            &[
                CLUSTER,
                NAMESPACE,
                may("pod", "Pod"),
                may("selector", "Labels instead: app=shop"),
                may("container", "Container of the pod"),
                yes("previous", "Of the container before it was started again"),
                may("text", "Only lines with this text"),
                number("limit", "Newest lines to look at. Default: 200"),
            ],
        ),
    ),
    // --- history
    tool(
        "history",
        "history",
        Free,
        "Read the history",
        "What was done in the IDE: runs, commits, sent messages, changes of agents and notes, newest first.",
        &[
            may("ticket", "Only of this ticket"),
            may("since", "Date, such as 2026-01-31"),
            LIMIT,
        ],
    ),
    // --- team, only for a session that may lead one
    tool(
        "skills",
        SKILLS,
        Free,
        "List skills",
        "All skills you can use, with what each is for.",
        &[],
    ),
    tool(
        "skill_read",
        SKILLS,
        Free,
        "Read a skill",
        "The words of a skill, or a file of it. Read one before you do work that it is for.",
        &[
            must("name", "Name of the skill"),
            may(
                "file",
                "One of its other files, such as references/names.md",
            ),
        ],
    ),
    // --- memory
    tool(
        "memory_note",
        MEMORY,
        Free,
        "Keep a note",
        "Keeps one thing for later sessions of all agents: what the person wants or decided, a correction, a trap, steps that worked. One or two sentences, with the reason. No secrets, nothing that the code or its files say, nothing for just this task.",
        &[
            must("note", "The note, clear without this talk"),
            pick(
                "about",
                false,
                "`me` is how the person wants to be dealt with, `code` style and libraries, `project` decisions and traps",
                &["me", "code", "project", "how-to", "correction"],
            ),
            pick(
                "scope",
                false,
                "Where it holds. Take `unsure` unless it is plain; the person is asked then",
                &["project", "organisation", "everywhere", "unsure"],
            ),
            may(
                "heard",
                "What the person typed about it, copied exactly. Without it the note is a guess of yours",
            ),
            may(
                "place_said",
                "Their words about where it holds, such as `in all my projects`, copied exactly",
            ),
            list("languages", "Only for code in these languages"),
            list(
                "files",
                "Only for work on files like these, if it holds for no others: `*Test.java`, `**/controller/**`",
            ),
            PROJECT,
        ],
    ),
    tool(
        "memory_find",
        MEMORY,
        Free,
        "Look into memory",
        "Notes from earlier sessions that have some of these words. Look before you ask the person how they want something, and before you repeat work that may have failed before.",
        &[
            may("words", "What it is about: names, libraries, a few words"),
            list(
                "files",
                "Files you are about to change: notes for them come first",
            ),
        ],
    ),
    tool(
        "memory_change",
        MEMORY,
        Free,
        "Change a note",
        "Puts a note right that is wrong or out of date, in place of a second one. A note of the person only with their words.",
        &[
            must("id", "As it stands in brackets before the note"),
            may("note", "What it is to say"),
            may("heard", "What the person typed about it, copied exactly"),
            may(
                "place_said",
                "Their words about where it holds, copied exactly",
            ),
            list(
                "files",
                "For which files alone it is to hold; empty: for all",
            ),
        ],
    ),
    tool(
        "memory_forget",
        MEMORY,
        Free,
        "Forget a note",
        "Lets go of a note that is wrong, or that the person wants forgotten.",
        &[
            must("id", "As it stands in brackets before the note"),
            may(
                "heard",
                "The words with which the person asked for it, copied exactly",
            ),
        ],
    ),
    tool(
        crate::recall::TOOL,
        MEMORY,
        Free,
        "Look into earlier sessions",
        "What the person and agents of any maker said in earlier sessions of this project: how something was solved, why it was decided, what was tried. Look before you ask the person about earlier work or work it out again. Answers with places, each with a link for the person; with `session` and `step` you read one in full.",
        &[
            may(
                "words",
                "What it was about: names, libraries, an error, a few words",
            ),
            may("session", "To read one place: its session, as it was given"),
            number("step", "To read one place: its step"),
        ],
    ),
    tool(
        "panel",
        PANELS,
        Free,
        "Show a panel",
        "Shows the person a small screen in the talk, drawn by the IDE. Clearer than text for several values, states, a comparison or a choice; do not repeat it in text. `state` is good, warn, bad, busy or off.",
        &[
            must("title", "What it shows, in a few words"),
            arg(
                "parts",
                Kind::Panel,
                true,
                "In order, each with one name: {text: markdown}, {figures: [{label, value, note, state}]}, {table: {columns: [], rows: [[text, number or {text, state}]]}}, {chart: {kind: bars|line, x: [], series: [{name, values: []}], unit}}, {states: [{name, state, note}]}, {steps: [{text, state}]}, {buttons: [{label, say}]}, {form: {say, fields: [{label, kind: text|number|choice|yes, options, value}]}}. Buttons and forms put `say` into the person's message box",
                &[],
            ),
            number("id", "Of a panel to change in place"),
        ],
    ),
    tool(
        "skill_add",
        SKILLS,
        Always,
        "Add a skill",
        "Adds a skill with all its files from a Git address, also of a folder in it (https://github.com/team/repo/tree/main/skills/x). The person sees what is in it first, and says where it goes. Never copy one yourself.",
        &[
            must("url", "As the person gave it"),
            may("name", "Which one, when there are several in it"),
            yes("project", "They said it is for the project"),
        ],
    ),
    tool(
        "skill_write",
        SKILLS,
        Always,
        "Keep a skill",
        "Writes or changes a skill of the person, only when they asked. They read it first and say where it goes. Keep it short: the steps, the commands, the pitfalls.",
        &[
            must(
                "name",
                "Small letters, digits and hyphens, such as release-notes",
            ),
            must(
                "about",
                "What it does and when to use it: agents choose it by this",
            ),
            must("text", "The instructions, in Markdown, without a head"),
            arg(
                "files",
                Kind::Files,
                false,
                "Scripts and other files beside it, new or changed; name them in the text",
                &[],
            ),
            yes("project", "They said it is for the project"),
        ],
    ),
    tool(
        "instruction_write",
        SKILLS,
        Always,
        "Keep an instruction",
        "Writes or changes an instruction that agents get at the start: how to work here, only when the person asked. They read it and say where it goes. Only what an agent cannot see in the code, in few words.",
        &[
            may(
                "title",
                "Its heading. Without one, `text` is the whole AGENTS.md of the project",
            ),
            must("text", "The words, in Markdown"),
            yes(
                "project",
                "Into AGENTS.md of the project: only when they say so",
            ),
        ],
    ),
    tool(
        "propose_plan",
        TEAM,
        Free,
        "Propose a plan",
        "Proposes parts of the task for other agents. The person agrees or not; then each part is begun by itself, in its order, in a copy of the repository of its own.",
        &[
            must("goal", "The whole task in one or two sentences"),
            arg("parts", Kind::Parts, true, "The parts", &[]),
        ],
    ),
    tool(
        "check_workers",
        TEAM,
        Free,
        "Look at the swarm",
        "How each part stands. You are told when they are done: do not call this again and again.",
        &[],
    ),
    tool(
        "get_result",
        TEAM,
        Free,
        "Read a result",
        "What came of a part: its branch, its files and what its agent said at the end.",
        &[must("part", "Name of the part")],
    ),
    tool(
        "message_worker",
        TEAM,
        Free,
        "Write to the swarm",
        "Sends the agent of a part more words: a correction, an answer, or what is missing. It goes on with them.",
        &[
            must("part", "Name of the part"),
            must("text", "What to say to it"),
        ],
    ),
];

/// Steps of a plan for Git, as JSON Schema.
fn steps() -> Value {
    let text = |about: &str| json!({ "type": "string", "description": about });
    let list = |about: &str| json!({ "type": "array", "items": { "type": "string" }, "description": about });
    json!({ "type": "array", "items": {
        "type": "object",
        "properties": {
            "goal": {
                "type": "string",
                "enum": crate::git_goals::GOALS.iter().filter(|g| **g != "split").collect::<Vec<_>>(),
                "description": "sync = fetch and bring the branch up to date. undo {count} takes the last commits back, squash {count, message} joins them, amend {message or paths}, rework {todo} rewords, joins, drops or orders older ones. reset {to, mode soft|mixed|hard}, move {from: first commit, branch}, checkout {to}. shelve {message, paths}, unshelve / drop_shelf / apply_stash / drop_stash {name: id}, unstash = the last one. worktree {branch, from}, remove_worktree {name: folder}. take_back {number} from `git_look` undo",
            },
            "branch": text("Of merge, switch, branch, delete_branch, rename_branch, worktree, move"),
            "from": text("Where a new branch begins"),
            "to": text("New name of a branch; commit of reset, checkout, tag"),
            "onto": text("rebase: the new base"),
            "name": text("Of a tag, or an id"),
            "message": text("Of commit, squash, amend, stash, shelve, tag"),
            "mode": text("sync: rebase, ff or merge"),
            "remote": text("Default: origin"),
            "commits": list("cherry_pick, revert: oldest first"),
            "paths": list("commit, amend, stash, shelve, discard, unshelve: only these files"),
            "count": { "type": "integer" },
            "number": { "type": "integer" },
            "todo": { "type": "array", "items": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["pick", "reword", "squash", "fixup", "drop", "edit"] },
                    "commit": { "type": "string" },
                    "message": { "type": "string" },
                },
                "required": ["action", "commit"],
            }, "description": "Only the commits that change; name all, oldest first, for another order" },
        },
        "required": ["goal"],
        "additionalProperties": false,
    } })
}

/// A tool by its name.
pub(crate) fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

impl Tool {
    /// Its parameters as JSON Schema.
    pub(crate) fn schema(&self) -> Value {
        let mut all = Map::new();
        for a in self.args {
            let mut p = match a.kind {
                Kind::Text => json!({ "type": "string" }),
                Kind::Number => json!({ "type": "integer", "minimum": 0 }),
                Kind::Yes => json!({ "type": "boolean" }),
                Kind::List => json!({ "type": "array", "items": { "type": "string" } }),
                Kind::Names => {
                    json!({ "type": "object", "additionalProperties": { "type": "string" } })
                }
                Kind::Panel => json!({ "type": "array", "items": { "type": "object" } }),
                Kind::Files => json!({ "type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Below the folder of the skill, such as scripts/check.sh" },
                        "text": { "type": "string", "description": "All of the file" },
                    },
                    "required": ["path", "text"],
                    "additionalProperties": false,
                } }),
                Kind::Steps => steps(),
                Kind::Parts => {
                    let text = |about: &str| json!({ "type": "string", "description": about });
                    json!({ "type": "array", "items": {
                        "type": "object",
                        "properties": {
                            "name": text("Short and unique, such as api"),
                            "title": text("What it does, in a few words"),
                            "brief": text("All its agent has to know: it sees nothing of this session. What to do, where, what done looks like, how to check it"),
                            "after": { "type": "array", "items": { "type": "string" }, "description": "Names of parts whose work it builds on" },
                            "folder": text("Which folder of this session, or which repository inside it, if there are several: its name or its path"),
                            "size": { "type": "string", "enum": ["small", "usual", "hard"], "description": "How heavy it is: `small` is simple and clear work for a quick model (texts, renames, plain tests), `hard` needs the best one (design, concurrency, subtle bugs)" },
                            "check": text("One command that shows whether this part works, run by the IDE in the part's folder once its agent is done, such as `./mvnw -q -pl orders test`. As narrow as it can be. Leave it out if nothing can check it"),
                            "skills": { "type": "array", "items": { "type": "string" }, "description": "Names of skills its agent has to work by, from the list you were told" },
                            "agent": text("Id of another agent, only if the person named one"),
                            "model": text("Name of a model, only if the person named one"),
                        },
                        "required": ["name", "title", "brief"],
                        "additionalProperties": false,
                    } })
                }
            };
            p["description"] = json!(a.about);
            if !a.one_of.is_empty() {
                p["enum"] = json!(a.one_of);
            }
            all.insert(a.name.to_owned(), p);
        }
        let must: Vec<&str> = self
            .args
            .iter()
            .filter(|a| a.must)
            .map(|a| a.name)
            .collect();
        json!({ "type": "object", "properties": all, "required": must, "additionalProperties": false })
    }

    /// The tool as MCP tells it.
    pub(crate) fn told(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.about,
            "inputSchema": self.schema(),
            "annotations": {
                "title": self.title,
                "readOnlyHint": self.need <= Need::Look,
                "destructiveHint": self.need == Need::Always,
                "openWorldHint": self.need != Need::Free,
            },
        })
    }

    /// Checks what an agent gave; a number written as text is taken as one.
    pub(crate) fn take(&self, given: Value) -> Result<Map<String, Value>, String> {
        let mut given = match given {
            Value::Object(m) => m,
            Value::Null => Map::new(),
            _ => return Err("the arguments are not an object".to_owned()),
        };
        let mut out = Map::new();
        for a in self.args {
            let v = given.remove(a.name).unwrap_or(Value::Null);
            let v = match (a.kind, v) {
                (_, Value::Null) => Value::Null,
                (Kind::Text, Value::String(s)) if s.trim().is_empty() => Value::Null,
                (Kind::Text, v @ Value::String(_)) => v,
                (Kind::Text, v @ (Value::Number(_) | Value::Bool(_))) => json!(v.to_string()),
                // A body or a value given as JSON and not as its text.
                (Kind::Text, v) if matches!(a.name, "body" | "value") => json!(v.to_string()),
                (Kind::Number, v) => {
                    let n = v
                        .as_u64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
                    json!(n.ok_or_else(|| format!("`{}` is a whole number", a.name))?)
                }
                (Kind::Yes, v @ Value::Bool(_)) => v,
                (Kind::Yes, Value::String(s)) if s == "true" || s == "false" => {
                    json!(s == "true")
                }
                (Kind::List, Value::String(s)) => json!([s]),
                (Kind::List, Value::Array(l)) if l.iter().all(Value::is_string) => json!(l),
                (Kind::Parts | Kind::Files | Kind::Steps | Kind::Panel, v @ Value::Array(_)) => v,
                // Some agents write a list as its text.
                (Kind::Parts | Kind::Files | Kind::Steps | Kind::Panel, Value::String(s)) => {
                    serde_json::from_str(&s)
                        .ok()
                        .filter(Value::is_array)
                        .ok_or_else(|| format!("`{}` is a list", a.name))?
                }
                (Kind::Names, Value::Object(m)) => Value::Object(
                    m.into_iter()
                        .map(|(k, v)| match v {
                            Value::String(_) => (k, v),
                            v => (k, json!(v.to_string())),
                        })
                        .collect(),
                ),
                _ => return Err(format!("`{}` has the wrong form", a.name)),
            };
            if v.is_null() {
                if a.must {
                    return Err(format!("`{}` is missing: {}", a.name, a.about));
                }
                continue;
            }
            if !a.one_of.is_empty() && !a.one_of.iter().any(|o| v == *o) {
                return Err(format!("`{}` is one of: {}", a.name, a.one_of.join(", ")));
            }
            out.insert(a.name.to_owned(), v);
        }
        if let Some(k) = given.keys().next() {
            let known: Vec<&str> = self.args.iter().map(|a| a.name).collect();
            return Err(format!(
                "`{k}` is not known here; there is: {}",
                known.join(", ")
            ));
        }
        Ok(out)
    }

    /// What a call is about, in one line: "Read messages: orders".
    pub(crate) fn says(&self, args: &Map<String, Value>) -> String {
        const SHOWN: &[&str] = &[
            "goal",
            "do",
            "how",
            "method",
            "name",
            "command",
            "kind",
            "text",
            "topic",
            "group",
            "table",
            "pod",
            "selector",
            "file",
            "tests",
            "path",
            "url",
            "part",
            "what",
            "expression",
            "commit",
            "number",
        ];
        let word = |k: &&str| -> Option<String> {
            let known = self.args.iter().any(|a| a.name == *k);
            match args.get(*k).filter(|_| known)? {
                Value::String(s) => Some(crate::session::title_of(s)),
                Value::Number(n) => Some(n.to_string()),
                Value::Array(l) => {
                    let first = l.first()?.as_str()?.to_owned();
                    Some(match l.len() {
                        1 => first,
                        n => format!("{first} and {} more", n - 1),
                    })
                }
                _ => None,
            }
        };
        let about: Vec<String> = SHOWN.iter().filter_map(word).collect();
        let at = args
            .get(self.at)
            .and_then(Value::as_str)
            .filter(|_| !matches!(self.at, "" | "url"));
        let mut s = self.title.to_owned();
        if !about.is_empty() {
            s = format!("{s}: {}", about.join(" "));
        }
        if let Some(at) = at {
            s = format!("{s} ({at})");
        }
        s
    }

    /// The whole of what will be done, where one line does not say it.
    pub(crate) fn whole(&self, args: &Map<String, Value>) -> Option<String> {
        let text = |k: &str| args.get(k).and_then(Value::as_str);
        let key = match self.name {
            "database_query" => "sql",
            "database_change" => {
                let l: Vec<&str> = args
                    .get("sql")?
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .collect();
                return Some(l.join(";\n"));
            }
            "skill_write" => {
                let mut all = format!("{}\n\n{}", text("about")?, text("text")?);
                for f in args
                    .get("files")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let word = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or_default();
                    all.push_str(&format!("\n\n--- {}\n{}", word("path"), word("text")));
                }
                return Some(all);
            }
            "instruction_write" => {
                let t = text("title")
                    .map(|t| format!("## {t}\n\n"))
                    .unwrap_or_default();
                return Some(format!("{t}{}", text("text")?));
            }
            "run_setting_write" | "project_change" | "build_run" => {
                let line = |v: &Value| match v {
                    Value::String(s) => s.clone(),
                    Value::Array(a) => a
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" "),
                    Value::Object(o) => o
                        .iter()
                        .map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or_default()))
                        .collect::<Vec<_>>()
                        .join(", "),
                    v => v.to_string(),
                };
                let all: Vec<String> = args
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k.replace('_', " "), line(v)))
                    .collect();
                return Some(all.join("\n"));
            }
            "git_commit" => "message",
            "pull_request_note" => {
                let more = text("suggestion").map(|s| format!("\n\nSuggested lines:\n{s}"));
                return Some(format!("{}{}", text("text")?, more.unwrap_or_default()));
            }
            "kafka_send" => "value",
            "request_send" => "body",
            "debug_evaluate" => "expression",
            // Nobody agrees to a command whose end they did not see.
            "terminal_run" | "kube_connect" | "kube_sign_in" => {
                let c = text("command")?;
                return (crate::session::title_of(c) != c).then(|| c.to_owned());
            }
            _ => return None,
        };
        text(key).map(str::to_owned)
    }

    /// Its kind of step, as ACP names them, for the list of what was done.
    pub(crate) fn step(&self) -> &'static str {
        match (self.need, self.group) {
            (Need::Free, "code") => "search",
            (Need::Free | Need::Look, _) => "read",
            _ => "execute",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_whole() {
        let mut names = std::collections::HashSet::new();
        for t in TOOLS {
            assert!(names.insert(t.name), "{} twice", t.name);
            assert!(GROUPS.iter().any(|g| g.key == t.group), "{}", t.group);
            assert!(t.at.is_empty() || t.args.iter().any(|a| a.name == t.at));
            assert!(t.name.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
            assert_eq!(t.told()["inputSchema"]["type"], "object");
        }
        for g in GROUPS {
            assert!(TOOLS.iter().any(|t| t.group == g.key), "{} is empty", g.key);
        }
        // All of it goes only to agents outside; a session carries far less, see `serve::list`.
        let size: usize = TOOLS
            .iter()
            .filter(|t| t.group != MEMORY)
            .map(|t| t.told().to_string().len())
            .sum();
        assert!(size < 66_000, "{size}");
    }

    #[test]
    fn arguments_are_checked() {
        let t = find("kafka_messages").unwrap();
        let ok = json!({ "cluster": "a", "topic": "t", "limit": "5", "text": "" });
        let got = t.take(ok).unwrap();
        assert_eq!(got["limit"], 5);
        assert!(!got.contains_key("text"));
        assert!(
            t.take(json!({ "cluster": "a" }))
                .unwrap_err()
                .contains("topic")
        );
        let odd = json!({ "cluster": "a", "topic": "t", "from": "monday" });
        assert!(t.take(odd).unwrap_err().contains("latest, beginning"));
        let odd = json!({ "cluster": "a", "topic": "t", "offset": 3 });
        assert!(t.take(odd).unwrap_err().contains("`offset` is not known"));
        let body = find("request_send").unwrap();
        let got = body
            .take(json!({ "url": "http://a", "body": { "n": 1 } }))
            .unwrap();
        assert_eq!(got["body"], "{\"n\":1}");
    }

    #[test]
    fn a_call_is_told_in_a_line() {
        let says = |n: &str, v: Value| {
            let t = find(n).unwrap();
            t.says(&t.take(v).unwrap())
        };
        assert_eq!(
            says(
                "kafka_messages",
                json!({ "cluster": "Shop", "topic": "orders" })
            ),
            "Read messages: orders (Shop)"
        );
        assert_eq!(
            says("container_do", json!({ "name": "db", "do": "stop" })),
            "Change a container: stop db"
        );
        assert_eq!(says("projects", Value::Null), "List projects");
        // This line goes to the log, which cannot forget.
        let note = json!({ "note": "Use AssertJ", "heard": "AssertJ!", "scope": "project" });
        assert_eq!(says("memory_note", note), "Keep a note");
        assert_eq!(
            says("memory_find", json!({ "words": "AssertJ" })),
            "Look into memory"
        );
        assert_eq!(
            says("past_sessions", json!({ "words": "timeout" })),
            "Look into earlier sessions"
        );
    }
}
