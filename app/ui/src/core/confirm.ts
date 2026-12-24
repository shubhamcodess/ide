/** Asks before something is lost: two answers, the careful one is Esc. */
import { openPicker } from "./palette";

export const askConfirm = (q: { title: string; body: string; action: string }): Promise<boolean> =>
  new Promise((answer) =>
    openPicker({
      title: q.title,
      placeholder: q.body,
      items: () => [
        { id: "yes", label: q.action, description: q.body, run: () => answer(true) },
        { id: "no", label: "Cancel", run: () => answer(false) },
      ],
      onCancel: () => answer(false),
    }),
  );
