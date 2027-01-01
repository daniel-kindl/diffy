import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { drawWhatsNew } from "./whatsNew";

class FixtureNode {
  className = "";
  title = "";
  dataset: Record<string, string> = {};
  attributes: Record<string, string> = {};
  children: (FixtureNode | string)[] = [];
  constructor(readonly tag: string) {}
  append(...children: (FixtureNode | string)[]) {
    this.children.push(...children);
  }
  replaceChildren(...children: (FixtureNode | string)[]) {
    this.children = children;
  }
  setAttribute(name: string, value: string) {
    this.attributes[name] = value;
  }
  get textContent(): string {
    return this.children.map((c) => (typeof c === "string" ? c : c.textContent)).join("");
  }
  find(tag: string): FixtureNode[] {
    return this.children.flatMap((c) =>
      typeof c === "string" ? [] : [...(c.tag === tag ? [c] : []), ...c.find(tag)],
    );
  }
}

const LOG = `## [Unreleased]

### Added

- Next

## [1.1.0] - 2026-12-28

### Fixed

- One
- Two
- Three

### Added

- The **new** thing

## [1.0.0] - 2026-12-27

Only a text.
`;

beforeEach(() => {
  const createElement = (tag: string) => new FixtureNode(tag);
  vi.stubGlobal("document", {
    createElement,
    createElementNS: (_: string, tag: string) => createElement(tag),
  });
});
afterEach(() => vi.unstubAllGlobals());

const draw = (released: boolean, log = LOG) => {
  const page = new FixtureNode("div");
  drawWhatsNew(page as unknown as HTMLElement, log, released);
  return page;
};

it("shows a release with its changes, new ones first, and folds many fixes", () => {
  const page = draw(true);
  expect(page.textContent).not.toContain("Next");
  expect(page.find("h3").map((h) => h.textContent)).toEqual(["1.1.0", "Earlier"]);
  expect(page.children[0]).toMatchObject({ textContent: "1.1.0Installed28 December 2026" });
  const now = page.children[1] as FixtureNode;
  expect(now.find("li")[0]?.textContent).toBe("New: The new thing");
  expect(now.find("strong")[0]?.textContent).toBe("new");
  expect(now.find("summary")[0]?.textContent).toBe("3 fixes");
  expect(now.find("details")[0]?.find("li")).toHaveLength(3);
});

it("shows the earlier versions, also one with only a text", () => {
  const earlier = draw(true).children[3] as FixtureNode;
  expect(earlier.find("summary").map((s) => s.textContent)).toEqual(["1.0.027 December 2026"]);
  expect(earlier.textContent).toContain("Only a text.");
});

it("shows what is not released only in a build that is not a release", () => {
  expect(draw(false).find("h3")[0]?.textContent).toBe("Next version");
  const empty = LOG.replace("### Added\n\n- Next\n\n", "");
  expect(draw(false, empty).find("h3")[0]?.textContent).toBe("1.1.0");
});
