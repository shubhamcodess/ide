/** The sections of Settings in their groups, and what is on pages of their own, for the search. */
export const SECTIONS: { group: string; items: string[] }[] = [
  { group: "Look", items: ["Appearance", "Keymap", "Tools"] },
  {
    group: "Editor",
    items: ["Editor", "Code style", "Java and Kotlin", "File types", "Templates"],
  },
  { group: "Build and run", items: ["Build tools", "Running", "HTTP requests"] },
  {
    group: "Agents",
    items: [
      "Agents",
      "Voice",
      "Skills",
      "Instructions",
      "Memory",
      "Hooks",
      "Agent plugins",
      "MCP servers",
    ],
  },
  { group: "Work", items: ["Accounts", "Git", "Local history", "Security"] },
  { group: "The app", items: ["Updates"] },
  { group: "All", items: ["Advanced", "Company policy"] },
];

const PAGES: Record<string, string[]> = {
  "Code style": [
    "Indentation, tabs and spaces",
    "Longest line, line width",
    "Formatter file for Java",
    "Imports with *, star imports",
    "Order of import groups",
    "Organise imports on save",
    "Reformat on save",
    "Blanks at the end of lines, trailing whitespace",
    "New line at the end of the file",
  ],
  "Java and Kotlin": [
    "Suggestions, completion",
    "Static members to offer",
    "Classes never to offer",
    "Warnings, inspections, compiler",
    "Memory of the language services",
  ],
  "File types": ["What a file is read as, by its name", "Files that are not shown, ignored"],
  Running: [
    "Start applications faster (CDS)",
    "Freeze applications (CRaC)",
    "Memory for everything that is started",
    "Economy for a small computer",
    "Trusted folders",
  ],
  "Build tools": [
    "Maven home",
    "Maven user settings file",
    "Local repository",
    "Options and memory of Maven",
    "Maven threads",
    "Maven snapshots",
    "Gradle home",
    "Gradle user home",
    "Options and memory of Gradle",
    "Work offline",
  ],
  Tools: ["Panels and their places", "Buttons of the side bars"],
  Agents: [
    "Allowed without a question, permissions",
    "What sends a message",
    "Logs for agents",
    "Hide secrets in logs",
    "Keep sessions",
    "Keep the computer awake",
    "Copilot with your own key or model, API key",
    "Ollama, LM Studio, OpenRouter, Azure, OpenAI, Anthropic",
    "A model of your own",
    "Inline suggestions",
  ],
  Voice: ["Microphone", "Language of speech", "Reading aloud"],
  Skills: ["Skills of agents"],
  Instructions: ["Instructions for agents, rules"],
  Memory: ["Memory for agents", "Notes agents keep", "Learn from corrections"],
  Hooks: ["Hooks of agents"],
  "Agent plugins": ["Plugins of agents"],
  "MCP servers": ["MCP servers for agents"],
  Templates: ["Live templates, abbreviations"],
  Keymap: ["Keys, shortcuts", "Keys of IntelliJ IDEA or VS Code"],
  Accounts: ["Sign in, tokens and keys", "Organisations"],
};
/** What is on pages of their own and matches: its words and the page. */
export function onPages(matches: (text: string) => boolean): { title: string; section: string }[] {
  return Object.entries(PAGES).flatMap(([section, titles]) =>
    titles
      .filter((t) => matches(`${section} ${t}`.toLowerCase()))
      .map((title) => ({ title, section })),
  );
}
