/** Which part of the Git panel is looked at: the commit, or what was kept aside. */
import { createSignal } from "solid-js";
import { openView } from "./layout";

export type GitTab = "commit" | "shelf" | "stash" | "past";
export const GIT_TABS: { id: GitTab; label: string; title: string }[] = [
  { id: "commit", label: "Commit", title: "Changed files, commit, pull and push" },
  { id: "shelf", label: "Shelf", title: "Changes of chosen files, put aside under a name" },
  { id: "stash", label: "Stash", title: "The stashes of Git" },
  { id: "past", label: "Local history", title: "Every version the app kept, without Git" },
];
export const [gitTab, setGitTab] = createSignal<GitTab>("commit");

export function openGitTab(tab: GitTab) {
  setGitTab(tab);
  openView("changes", { singleton: true, where: "left" });
}
