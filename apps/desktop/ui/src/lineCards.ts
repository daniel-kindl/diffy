// Cards between the lines of an editor (#652). Monaco puts the text above its view zones,
// so a control in a zone gets no click. The zone only makes the space, and the card is an
// overlay that follows the zone.
import * as monaco from "monaco-editor/editor/editor.api.js";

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

/** Show the cards in `editor`, with blank space of the same height in `other`. `spaceAfter`
 * is the height of the blank space between a row and its card. */
export function placeCards(
  editor: Editor,
  other: Editor | undefined,
  places: readonly Place[],
  spaceAfter: (row: number) => number = () => 0,
): () => void {
  const cards = places.map((place) => placeCard(editor, other, place));
  // A card far from the visible lines is still in the Tab order, and the form of a new
  // finding can start below the last visible line: what has the focus is always in view.
  const reveal = (at: number) => {
    const card = cards[at];
    if (!card) return;
    // The browser may have scrolled the frame of the editor for the focus.
    const end = editor.getDomNode();
    for (let e = card.box.parentElement; e && e !== end; e = e.parentElement) e.scrollTop = 0;
    const above = cards.slice(0, at).filter((c, i) => places[i]?.row === places[at]?.row);
    const row = places[at]?.row ?? 1;
    const top =
      editor.getBottomForLineNumber(row) +
      spaceAfter(row) +
      above.reduce((sum, c) => sum + c.box.offsetHeight, 0);
    const lowest = top + card.box.offsetHeight - editor.getLayoutInfo().height;
    editor.setScrollTop(Math.min(top, Math.max(editor.getScrollTop(), lowest)));
  };
  cards.forEach(({ box }, i) => {
    // A press on a button gives it the focus. If the card moved then, the release would
    // miss the button, and the browser would send no click.
    let pressed = false;
    box.addEventListener("mousedown", () => {
      pressed = true;
      setTimeout(() => (pressed = false));
    });
    box.addEventListener("focusin", () => {
      if (!pressed) reveal(i);
    });
  });
  return () => {
    for (const card of cards) card.undo();
  };
}

function placeCard(
  editor: Editor,
  other: Editor | undefined,
  place: Place,
): { box: HTMLElement; undo: () => void } {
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
  const undo = () => {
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
  return { box, undo };
}

/**
 * A button beside the line under the pointer. It is for the pointer only: with the
 * keyboard, the bar of the review adds a finding at the selected lines. `lineAt` gives the
 * line of a row, or undefined for a row that gets no button, such as folded lines.
 */
export function hoverButton(
  editor: Editor,
  lineAt: (row: number) => number | undefined,
  press: (line: number) => void,
): { dispose(): void } {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "line-add";
  button.tabIndex = -1;
  button.setAttribute("aria-hidden", "true");
  button.title = "Add finding";
  button.textContent = "+";
  button.hidden = true;
  let line = 0;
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
  button.addEventListener("click", () => press(line));
  const events = [
    editor.onMouseMove((e) => {
      if (e.target.element === button) return;
      const at = e.target.position?.lineNumber;
      const found = at === undefined ? undefined : lineAt(at);
      button.hidden = found === undefined;
      if (at === undefined || found === undefined) return;
      row = at;
      line = found;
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
