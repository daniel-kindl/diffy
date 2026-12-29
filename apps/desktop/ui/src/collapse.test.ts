import { describe, expect, it } from "vitest";
import {
  besideMarker,
  collapseSideBySide,
  firstNumberFrom,
  markerHiding,
  rowAtOrAfter,
  rowOf,
} from "./collapse";
import type { Hunk } from "./hunks";

const numbered = (n: number, mark = "") =>
  Array.from({ length: n }, (_, i) => `l${String(i + 1)}${mark}`).join("\n") + "\n";

describe("collapseSideBySide", () => {
  const base = numbered(20);
  // Line 10 changes.
  const head = base.replace("l10\n", "L10\n");
  const hunks: Hunk[] = [{ base: { start: 9, end: 10 }, head: { start: 9, end: 10 } }];

  it("folds each long unchanged run into one marker row on both sides", () => {
    const c = collapseSideBySide(base, head, hunks, 3, new Map());
    expect(c.base.split("\n").filter(Boolean)).toEqual([
      "6 unchanged lines",
      "l7",
      "l8",
      "l9",
      "l10",
      "l11",
      "l12",
      "l13",
      "7 unchanged lines",
    ]);
    expect(c.head.split("\n").filter(Boolean)[4]).toBe("L10");
    // The hunk moves with the text, and the markers keep the rows aligned.
    expect(c.hunks).toEqual([{ base: { start: 4, end: 5 }, head: { start: 4, end: 5 } }]);
    expect(c.baseNumbers).toEqual([null, 7, 8, 9, 10, 11, 12, 13, null]);
    expect(c.headNumbers).toEqual(c.baseNumbers);
    expect(c.markers).toEqual([
      { rows: { base: 1, head: 1 }, run: 0, hidden: { base: 1, head: 1, count: 6 } },
      { rows: { base: 9, head: 9 }, run: 1, hidden: { base: 14, head: 14, count: 7 } },
    ]);
  });

  it("shows an expanded run in full", () => {
    const c = collapseSideBySide(base, head, hunks, 3, new Map([[0, Infinity]]));
    expect(c.markers.map((m) => [m.rows.base, m.run])).toEqual([[14, 1]]);
    expect(c.baseNumbers.slice(0, 3)).toEqual([1, 2, 3]);
  });

  it("opens a run beside its changes, and keeps the rest folded", () => {
    const b = numbered(200);
    const h = b.replace("l101\n", "new\n").replace("l161\n", "new\n");
    const hs: Hunk[] = [
      { base: { start: 100, end: 101 }, head: { start: 100, end: 101 } },
      { base: { start: 160, end: 161 }, head: { start: 160, end: 161 } },
    ];
    const hidden = (open: [number, number][]) =>
      collapseSideBySide(b, h, hs, 3, new Map(open)).markers.map((m) => [
        m.hidden.head,
        m.hidden.head + m.hidden.count - 1,
      ]);
    expect(hidden([])).toEqual([
      [1, 97],
      [105, 157],
      [165, 200],
    ]);
    expect(
      hidden([
        [0, 20],
        [1, 20],
        [2, 20],
      ]),
    ).toEqual([
      [1, 77],
      [125, 137],
      [185, 200],
    ]);
    expect(hidden([[1, 40]]).map(([first]) => first)).toEqual([1, 165]);
  });

  it("opens a text with no change from its start", () => {
    const c = collapseSideBySide(numbered(50), numbered(50), [], 3, new Map([[0, 20]]));
    expect(c.markers.map((m) => m.hidden)).toEqual([{ base: 21, head: 21, count: 30 }]);
  });

  it("keeps a run that hides one line or fewer", () => {
    const c = collapseSideBySide(base, head, hunks, 10, new Map());
    expect(c.markers).toEqual([]);
    expect(c.base).toBe(base);
  });

  it("uses the head numbers after an insertion", () => {
    const h = numbered(20).replace("l10\n", "l10\nnew\n");
    const ins: Hunk[] = [{ base: { start: 10, end: 10 }, head: { start: 10, end: 11 } }];
    const c = collapseSideBySide(base, h, ins, 3, new Map());
    expect(c.baseNumbers).toEqual([null, 8, 9, 10, 11, 12, 13, null]);
    expect(c.hunks).toEqual([{ base: { start: 4, end: 4 }, head: { start: 4, end: 5 } }]);
    expect(c.headNumbers).toEqual([null, 8, 9, 10, 11, 12, 13, 14, null]);
  });

  it("collapses a text with no change into one run", () => {
    const c = collapseSideBySide(base, base, [], 3, new Map());
    expect(c.base).toBe("20 unchanged lines\n");
    expect(c.markers.map((m) => [m.rows.base, m.run])).toEqual([[1, 0]]);
  });

  it("keeps a run that hides exactly one line and folds one that hides two", () => {
    // 5 lines before the change, context 3 after: hidden = 5 - 3 = 2 for the leading run.
    const b = numbered(12);
    const h = b.replace("l6\n", "L6\n");
    const one: Hunk[] = [{ base: { start: 5, end: 6 }, head: { start: 5, end: 6 } }];
    expect(collapseSideBySide(b, h, one, 4, new Map()).markers.map((m) => m.run)).toEqual([1]);
    expect(collapseSideBySide(b, h, one, 3, new Map()).markers.map((m) => m.run)).toEqual([0, 1]);
  });

  it("handles a hunk at the start, adjacent hunks and a deletion", () => {
    const b = numbered(10);
    const h = b.replace("l1\nl2\n", "L\n").replace("l5\n", "");
    const hs: Hunk[] = [
      { base: { start: 0, end: 2 }, head: { start: 0, end: 1 } },
      { base: { start: 4, end: 5 }, head: { start: 3, end: 3 } },
    ];
    const c = collapseSideBySide(b, h, hs, 3, new Map());
    expect(c.hunks[0]).toEqual({ base: { start: 0, end: 2 }, head: { start: 0, end: 1 } });
    expect(c.baseNumbers.filter((n) => n === null)).toHaveLength(c.markers.length);
  });

  it("finds the marker that hides a line, and the row that shows one", () => {
    const c = collapseSideBySide(base, head, hunks, 3, new Map());
    expect(markerHiding(c.markers, "head", 3)?.run).toBe(0);
    expect(markerHiding(c.markers, "head", 14)?.run).toBe(1);
    expect(markerHiding(c.markers, "head", 20)?.run).toBe(1);
    expect(markerHiding(c.markers, "head", 10)).toBeUndefined();
    expect(rowOf(c.headNumbers, 10)).toBe(5);
    expect(rowOf(c.headNumbers, 3)).toBeUndefined();
  });

  it("counts the hidden lines of each side after an insertion", () => {
    const h = numbered(20).replace("l10\n", "l10\nnew\n");
    const ins: Hunk[] = [{ base: { start: 10, end: 10 }, head: { start: 10, end: 11 } }];
    const c = collapseSideBySide(base, h, ins, 3, new Map());
    // The trailing run starts at base line 11 and head line 12, and keeps 3 lines.
    expect(c.markers[1]?.hidden).toEqual({ base: 14, head: 15, count: 7 });
  });

  it("keeps the hidden ranges right for a middle run, a deletion and boundaries", () => {
    // Two changes with 14 unchanged lines between them, and a deletion in the first.
    const b = numbered(40);
    const h = b.replace("l5\n", "").replace("l26\n", "L26\n");
    const hs: Hunk[] = [
      { base: { start: 4, end: 5 }, head: { start: 4, end: 4 } },
      { base: { start: 25, end: 26 }, head: { start: 24, end: 25 } },
    ];
    const c = collapseSideBySide(b, h, hs, 3, new Map());
    const middle = c.markers.find((m) => m.run === 1);
    // The run holds base lines 6-25 and head lines 5-24; 3 lines are kept at each end.
    expect(middle?.hidden).toEqual({ base: 9, head: 8, count: 14 });
    expect(markerHiding(c.markers, "base", 8)).toBeUndefined();
    expect(markerHiding(c.markers, "base", 9)?.run).toBe(1);
    expect(markerHiding(c.markers, "base", 22)?.run).toBe(1);
    expect(markerHiding(c.markers, "base", 23)).toBeUndefined();
    // After the first run is expanded, the later marker still hides the same lines.
    const open = collapseSideBySide(b, h, hs, 3, new Map([[0, Infinity]]));
    expect(open.markers.find((m) => m.run === 1)?.hidden).toEqual(middle?.hidden);
  });

  it("finds the top line of a view and the row to scroll to", () => {
    // Rows: a marker, lines 7-9, a marker, lines 20-21.
    const numbers = [null, 7, 8, 9, null, 20, 21];
    expect(firstNumberFrom(numbers, 1)).toBe(7);
    expect(firstNumberFrom(numbers, 5)).toBe(20);
    expect(firstNumberFrom(numbers, 7)).toBe(21);
    expect(firstNumberFrom(numbers, 8)).toBeNull();
    expect(firstNumberFrom([], 1)).toBeNull();
    // A line that shows goes to its row, a folded line to the next shown row.
    expect(rowAtOrAfter(numbers, 8)).toBe(3);
    expect(rowAtOrAfter(numbers, 12)).toBe(6);
    expect(rowAtOrAfter(numbers, 22)).toBeNull();
  });
});

describe("collapseSideBySide with an ignored hunk", () => {
  it("keeps the ignored mark on the hunk of the collapsed text", () => {
    const base = numbered(20);
    const head = base.replace("l10\n", "l10\n\n");
    const c = collapseSideBySide(
      base,
      head,
      [{ base: { start: 10, end: 10 }, head: { start: 10, end: 11 }, ignored: true }],
      3,
      new Map(),
    );
    expect(c.hunks).toHaveLength(1);
    expect(c.hunks[0]?.ignored).toBe(true);
  });

  it("gives a marker the row of each side after a change with more lines on one side", () => {
    const base = Array.from({ length: 30 }, (_, i) => `l${String(i)}`).join("\n");
    const head = `${"new\n".repeat(2)}${base}`;
    const added = [{ base: { start: 0, end: 0 }, head: { start: 0, end: 2 } }];
    const c = collapseSideBySide(base, head, added);
    expect(c.markers.map((m) => m.rows)).toEqual([{ base: 4, head: 6 }]);
    expect(c.head.split("\n")[5]).toBe("27 unchanged lines");
  });
});

describe("besideMarker", () => {
  const text = numbered(20);
  const beside = (hunk: Hunk, run: number, context: number) =>
    besideMarker(collapseSideBySide(text, text, [hunk], context), run);

  it("is the line at the change, below the first marker and above the others", () => {
    const hunk = { base: { start: 9, end: 10 }, head: { start: 9, end: 10 } };
    expect(beside(hunk, 0, 3)).toEqual({ side: "head", row: 2, line: 7, step: 1 });
    expect(beside(hunk, 1, 3)).toEqual({ side: "head", row: 8, line: 13, step: -1 });
  });

  it("is a removed line when no line of the head is beside the marker", () => {
    const removed = (start: number) => {
      const hunk = { base: { start, end: start + 2 }, head: { start, end: start } };
      const head = text
        .split("\n")
        .filter((_, i) => i !== start && i !== start + 1)
        .join("\n");
      return collapseSideBySide(text, head, [hunk], 0);
    };
    expect(besideMarker(removed(9), 0)).toEqual({ side: "base", row: 2, line: 10, step: 1 });
    expect(besideMarker(removed(9), 1)).toEqual({ side: "base", row: 3, line: 11, step: -1 });
    // The marker is the first row of the head, but its change is above it.
    expect(besideMarker(removed(0), 1)).toEqual({ side: "base", row: 2, line: 2, step: -1 });
  });

  it("is nothing for a run that has no marker", () => {
    const hunk = { base: { start: 1, end: 2 }, head: { start: 1, end: 2 } };
    expect(beside(hunk, 0, 3)).toBeUndefined();
  });
});
