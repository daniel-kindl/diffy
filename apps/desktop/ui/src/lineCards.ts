// Cards between the lines of an editor (#652). Monaco puts the text above its view zones,
// so a control in a zone gets no click. The zone only makes the space, and the card is an
// overlay that follows the zone.
import type * as monaco from "monaco-editor/editor/editor.api.js";

type Editor = monaco.editor.IStandaloneCodeEditor;

export interface LineCard {
  /** The 1-based line of the new version that the card is below. */
  line: number;
  node: HTMLElement;
}

interface Place {
  /** The row that the card is below, and the row beside it in the other editor. */
  row: number;
  beside: number;
  node: HTMLElement;
}

/** Before the blank space of a hunk (10,000), which is after the same row. */
const ORDINAL = 1;
let cardIds = 0;

/** Show the cards in `editor`, with blank space of the same height in `other`. */
export function placeCards(
  editor: Editor,
  other: Editor | undefined,
  places: readonly Place[],
): () => void {
  const undo = places.map((place) => placeCard(editor, other, place));
  return () => {
    for (const u of undo) u();
  };
}

function placeCard(editor: Editor, other: Editor | undefined, place: Place): () => void {
  const id = ++cardIds;
  const box = document.createElement("div");
  box.className = "line-card";
  box.append(place.node);
  const widget: monaco.editor.IOverlayWidget = {
    getId: () => `diffy.card.${String(id)}`,
    getDomNode: () => box,
    getPosition: () => null,
  };
  const fit = () => {
    const { contentLeft, contentWidth, verticalScrollbarWidth } = editor.getLayoutInfo();
    box.style.left = `${String(contentLeft)}px`;
    box.style.width = `${String(Math.max(0, contentWidth - verticalScrollbarWidth))}px`;
  };
  fit();
  editor.addOverlayWidget(widget);
  const zones = [{ in: editor, after: place.row }];
  if (other) zones.push({ in: other, after: place.beside });
  const spaces = zones.map(({ in: owner, after }, i) => {
    const node = document.createElement("div");
    if (i > 0) node.className = "diffy-gap";
    const zone: monaco.editor.IViewZone = {
      afterLineNumber: after,
      ordinal: ORDINAL,
      heightInPx: box.offsetHeight,
      domNode: node,
      ...(i === 0 && {
        onDomNodeTop: (top: number) => {
          box.style.top = `${String(top)}px`;
        },
      }),
    };
    let zoneId = "";
    owner.changeViewZones((accessor) => {
      zoneId = accessor.addZone(zone);
    });
    return { owner, zone, zoneId };
  });
  // The text wraps in a narrower window, and the field of the notes can grow.
  const observer = new ResizeObserver(() => {
    const height = box.offsetHeight;
    for (const { owner, zone, zoneId } of spaces) {
      if (zone.heightInPx === height) continue;
      zone.heightInPx = height;
      owner.changeViewZones((accessor) => accessor.layoutZone(zoneId));
    }
  });
  observer.observe(box);
  const layout = editor.onDidLayoutChange(fit);
  // The card lies over the text, so the editor does not see the wheel.
  const wheel = (e: WheelEvent) => {
    const field = e.target instanceof Element ? e.target.closest("textarea") : null;
    if (field && field.scrollHeight > field.clientHeight) return;
    editor.setScrollTop(editor.getScrollTop() + e.deltaY);
    e.preventDefault();
  };
  box.addEventListener("wheel", wheel, { passive: false });
  return () => {
    observer.disconnect();
    layout.dispose();
    box.removeEventListener("wheel", wheel);
    // The node can be the form with its text: it leaves the box before the box goes.
    place.node.remove();
    editor.removeOverlayWidget(widget);
    for (const { owner, zoneId } of spaces) {
      owner.changeViewZones((accessor) => accessor.removeZone(zoneId));
    }
  };
}

/**
 * A button beside the line under the pointer. It is for the pointer only: with the
 * keyboard, the bar of the review adds a finding at the selected lines.
 */
export function hoverButton(editor: Editor, press: (row: number) => void): { dispose(): void } {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "line-add";
  button.tabIndex = -1;
  button.setAttribute("aria-hidden", "true");
  button.title = "Add finding";
  button.textContent = "+";
  button.hidden = true;
  let row = 0;
  const widget: monaco.editor.IOverlayWidget = {
    getId: () => "diffy.line-add",
    getDomNode: () => button,
    getPosition: () => null,
  };
  editor.addOverlayWidget(widget);
  const place = () => {
    button.style.top = `${String(editor.getTopForLineNumber(row) - editor.getScrollTop())}px`;
  };
  // The click must not take the selection: the finding can be for all of its lines.
  button.addEventListener("mousedown", (e) => e.preventDefault());
  button.addEventListener("click", () => press(row));
  const events = [
    editor.onMouseMove((e) => {
      const at = e.target.position?.lineNumber;
      if (e.target.element === button) return;
      button.hidden = at === undefined;
      if (at === undefined) return;
      row = at;
      place();
    }),
    editor.onMouseLeave((e) => {
      if (e.target?.element !== button) button.hidden = true;
    }),
    editor.onDidScrollChange(() => {
      button.hidden = true;
    }),
  ];
  return {
    dispose() {
      for (const event of events) event.dispose();
      editor.removeOverlayWidget(widget);
    },
  };
}
