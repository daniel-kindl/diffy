---
version: 1
slug: "apps-desktop-ui-index-html"
primary_target: "apps/desktop/ui/index.html"
related_targets: []
---

# Diffy workbench (apps/desktop/ui)

Scope: the whole desktop page, one surface. Mode: Operate. The visitor compares, inspects and reviews changes; the code area comes first.

Audience and job: developers who supervise human and AI-agent changes, often in short switches from an editor or agent session (PRODUCT.md).

Constraints: keep every element id and behavior that main.ts and the tools use; WCAG 2.2 AA; forced colors; keyboard first; WebKitGTK and WebView2; shipped as a series of small pull requests (#479 and later).

## Direction contract

THESIS: A restrained technical workbench where the diff owns the window. It refuses the category default of a toolbar that lists every option at equal weight.

OWN-WORLD: Graphite, zinc and porcelain neutrals with one Azure accent for primary actions, selection and focus; red, green and amber only for change and status (spec 15 tokens). System UI type on a 12/14/16/18 px scale, mono only for code. 4 px controls, 8 px overlays, one soft overlay shadow, separators instead of boxes. Translation: the spec 15 Border value is a quiet separator; control boundaries use zinc 500 for 3:1.

STORY: The person sees which comparison is open and its state at a glance, opens or switches inputs from one compact bar, reads the diff with its + - ~ marks, and records findings in a review panel without losing the code.

FIRST VIEWPORT: Top: comparison tabs, then a single primary bar (open, paste, swap, view) with Sessions and Profiles menus and a Comparison options popover. Left: the changed-file explorer. Centre: the split or unified diff at full height. Right or below: the review panel, collapsible. Bottom: a status bar with source labels, baseline, profile and live status.

FORM: The spec 14 to 16 workbench, pinned whole by the brief. Signature move: the change-glyph language, the gutter's + - ~ marks in the diff-state colours reused wherever a change is named (tabs, file rows, findings, status). seed: none (pinned) "restrained technical workbench, neutral surfaces, one blue accent, semantic red/green/amber only for status" and "top-level comparison/review navigation, changed-file explorer, central split/unified diff, contextual review panel and status area" (spec 14 and 16, confirmed by the owner on 2026-12-08).

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
