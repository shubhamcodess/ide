/**
 * Beside the code of containers: a triangle at `services:` and at each service
 * of a compose file, and at the first `FROM` of a Dockerfile. What they start
 * runs in a terminal with the engine's own tool, where its progress is seen.
 */
import { type Extension, RangeSet, StateField, type Text } from "@codemirror/state";
import { GutterMarker } from "@codemirror/view";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { iconElement } from "../kit/icons";
import { compose, dockerBuild, type FileAt } from "./fileActions";
import { gutterIcons } from "./iconGutter";

/** `service` is "" for all of them; null for a Dockerfile. */
export interface Place {
  line: number;
  service: string | null;
}
export const isCompose = (path: string) => /(^|\/)(docker-)?compose[^/]*\.ya?ml$/i.test(path);
export const isDockerfile = (path: string) =>
  /(^|\/)(dockerfile|containerfile)(\.[^/]+)?$|\.dockerfile$/i.test(path) &&
  // Code that writes such files only has the name.
  !/\.([mc]?js|tsx?|py|go|rs|rb|java|kt|md|txt|json|ya?ml|dockerignore)$/i.test(path);

export function placesOf(path: string, doc: Text): Place[] {
  const out: Place[] = [];
  if (isDockerfile(path)) {
    for (let n = 1; n <= doc.lines; n++)
      if (/^\s*FROM\s+\S/i.test(doc.line(n).text)) return [{ line: n, service: null }];
    return out;
  }
  // Services are the keys one step in; how wide a step is, the first of them says.
  let step = 0;
  let inside = false;
  for (let n = 1; n <= doc.lines; n++) {
    const { text } = doc.line(n);
    if (!text.trim() || /^\s*#/.test(text)) continue;
    const deep = text.length - text.trimStart().length;
    if (!deep) {
      if (inside) break;
      inside = /^["']?services["']?\s*:\s*(#.*)?$/.test(text);
      if (inside) out.push({ line: n, service: "" });
      continue;
    }
    if (!inside) continue;
    step ||= deep;
    const key = deep === step && /^\s+["']?([\w.-]+)["']?\s*:/.exec(text)?.[1];
    if (key) out.push({ line: n, service: key });
  }
  return out;
}

class Start extends GutterMarker {
  constructor(readonly place: Place) {
    super();
  }
  private get title() {
    const { service } = this.place;
    return service === null ? "Build this image" : service ? `Start ${service}` : "Start all of it";
  }
  override eq(o: Start) {
    return o.title === this.title;
  }
  override toDOM() {
    const el = document.createElement("span");
    el.className = "cm-mark down cm-box";
    el.title = this.title;
    el.setAttribute("aria-label", this.title);
    el.append(iconElement("play", 14));
    return el;
  }
}

function entries(f: FileAt, service: string | null): MenuEntry[] {
  if (service === null) return [{ label: "Build image", run: () => dockerBuild(f) }];
  const of = service ? ` ${service}` : "";
  const name = service || "all";
  return [
    { label: `Start ${name}`, run: () => compose(f, `up -d${of}`) },
    { label: `Build and start ${name}`, run: () => compose(f, `up -d --build${of}`) },
    { label: `Stop ${name}`, run: () => compose(f, `stop${of}`) },
    "-",
    { label: "Follow the log", run: () => compose(f, `logs -f --tail 200${of}`) },
    ...(service
      ? []
      : [{ label: "Stop and remove all", run: () => compose(f, "down") } as MenuEntry]),
  ];
}

export function containerMarks(f: FileAt): Extension {
  if (!isCompose(f.path) && !isDockerfile(f.path)) return [];
  const marks = (doc: Text) =>
    RangeSet.of(
      placesOf(f.path, doc).map((p) => new Start(p).range(doc.line(p.line).from)),
      true,
    ) as RangeSet<GutterMarker>;
  const field = StateField.define<RangeSet<GutterMarker>>({
    create: (s) => marks(s.doc),
    update: (was, tr) => (tr.docChanged ? marks(tr.state.doc) : was),
  });
  return [
    field,
    gutterIcons.of({
      icon: ".cm-box",
      markers: (v) => v.state.field(field),
      mousedown(view, line, event) {
        let place: Place | null = null;
        view.state.field(field).between(line.from, line.from, (_a, _b, m) => {
          if (m instanceof Start) place = m.place;
        });
        const p = place as Place | null;
        if (!p || (event as MouseEvent).button !== 0) return false;
        const el = event.target instanceof Element ? event.target.closest(".cm-box") : null;
        const box = el?.getBoundingClientRect();
        const { clientX, clientY } = event as MouseEvent;
        openContextMenu(box?.left ?? clientX, (box?.bottom ?? clientY) + 4, entries(f, p.service));
        return true;
      },
    }),
  ];
}
