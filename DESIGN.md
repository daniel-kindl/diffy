---
colors:
  chrome: { light: "#ececef", dark: "#141416" }
  chromeHover: { light: "#e0e0e4", dark: "#2b2b30" }
  surface: { light: "#ffffff", dark: "#202024" }
  surfaceRaised: { light: "#f4f4f5", dark: "#27272a" }
  separator: { light: "#d4d4d8", dark: "#3f3f46" }
  border: { light: "#71717a", dark: "#71717a" }
  text: { light: "#18181b", dark: "#fafafa" }
  textMuted: { light: "#52525b", dark: "#a1a1aa" }
  accent: { light: "#5b3df5", dark: "#b9a8ff" }
  onAccent: { light: "#ffffff", dark: "#18181b" }
  focus: { light: "#4527d6", dark: "#cfc4ff" }
  selection: { light: "#e6e1fe", dark: "#3a3162" }
  added: { light: "#166534", dark: "#86d99b" }
  removed: { light: "#b91c1c", dark: "#fca5a5" }
  modified: { light: "#92400e", dark: "#fcd34d" }
typography:
  ui: system-ui
  mono: Cascadia Mono, Consolas, DejaVu Sans Mono
  size: { sm: 0.75rem, md: 0.875rem, lg: 1rem, xl: 1.125rem, 2xl: 1.5rem }
spacing: { 1: 0.25rem, 2: 0.5rem, 3: 0.75rem, 4: 1rem, 6: 1.5rem }
radius: { sm: 4px, md: 6px, lg: 8px }
---

# Design

The values above come from `apps/desktop/ui/src/tokens.css`, which is the source. `tokens.test.ts` checks the contrast.

## The idea

A simple before and after. The code is the one raised surface. The bar, the file list and the panels are the quiet chrome around it.

## Layout

- The window has no top bar. The project is above the file list: the button of the list, its name and its branch. With the list closed, and in a narrow window, it stands before the name of the open file, on the same surface. Below 40rem it has a row of its own, and at 320 px the name of the file is above its controls.
- Each version is above its side, with **Swap sides** on the line between them. In a repository each version is a list with a search. They show also with no open file. In one column they are beside each other.
- A bar above the comparison is for the open file: its name with its folder in a muted color, previous and next with the number of changes, the next step of the review and the menu. What is unusual about the file has a second row: its name before, wrong bytes, and an encoding that is not UTF-8.
- Before is on the left, After is on the right. In a narrow window there is one column, and the file list opens over it.
- The file list shows for a repository and for two folders. Its button closes and opens it. The tabs show only with more than one comparison. The status line shows only when it has something to say.
- A repository has a heading for each folder with its full path and its count. Below it are the files, with no indent: the status mark and the name. At the end of a row are the open findings, the added and the removed lines, and a ring that fills when the file is reviewed. The reviewed files are at the end under **Reviewed**, closed at first. A file that gets its mark at its ring moves there when the pointer, or with the keyboard the focus, leaves the list. The scroll bar has its own place beside the rows. The progress of the review is a line below the two tabs. The filter is an icon in the search. Two folders have a tree.
- A review has no mode of its own. Its one filled button is at the end of the bar of the file: it marks the file and opens the next one. Its place and its width stay when its words change. All findings are cards in a tab beside the files, with **Copy findings** and **Export** at the end. A finding is a card below its line, on the After side. The other side stays level.
- **Settings** is the one place for the options. Its parts are at the side: Comparison, Files, Shortcuts and App. Each part has rows, and **Reset** in the bar is for the part that shows. A setting that is on or off is a switch.
- Settings, What's new, About, Sessions and pasted text are pages over the whole window: a bar with the way back, the title and at most one filled action, then one column of cards with rows.
- The start screen is one column of 45rem in the center. It has one list of projects with a search and **Open folder**: the name above the folder, and the branch at the end. Below it is a half for each side with **Swap sides** between them. A half takes a dropped file or folder. A side that is chosen shows its name. It has no filled button: the search has the focus.

## Rules

- A screen has one filled button at most.
- An icon is a line of 1.6 on a grid of 16, in the color of its text. It stands before the words of an action in the bar, the menu, the filter, the start screen and the card of a finding. The three dots of the menu are thicker. Alone it is only on a control that everybody knows, with a name and a tooltip.
- No text explains the screen. Labels, values and errors are enough.
- An empty or a failed state is one short message in the center.
- A status has a mark (`+`, `-`, `~`) and a color, never the color alone.
- A line that changed is removed in Before (red, `-`) and added in After (green, `+`). The changed words have the darker tint of their side.
- A version says where a side comes from, not the path: the bar of the file has its name.
- Each margin, padding and gap is a spacing token.

## Decision log

- 2026-12-28, approved: a simple before and after, with one bar and one menu.
- 2026-12-28, approved: full pages for Settings, About and Sessions, and a start screen with one half for each side (#651).
- 2026-12-28, approved: the findings of a review at their lines (#652).
- 2026-12-28, approved: the logo Fold, a letter D folded from one sheet, on violet `#5b3df5`.
- 2026-12-28, approved: **Open project** on the start screen.
- 2026-12-28, approved: red and green sides in place of yellow, short sources, and a card with the finding as its main text (#669).
- 2026-12-29, approved: **Review** in the bar, out of the menu (#688).
- 2026-12-29, approved: the folder in a muted color beside the file name (#688).
- 2026-12-29, approved: the changed lines, the open findings and the progress of the review in the file list (#688).
- 2026-12-29, approved: the recent projects on the start screen (#688).
- 2026-12-29, approved: the violet of the logo as the accent, in place of blue (#688).
- 2027-01-01, approved: the versions of a repository are chosen at **Before** and **After**, with **Swap sides** between them (#705). It replaces the dialog **Compare revisions**.
- 2027-01-01, requested by the owner: a spinner for a wait and a bar for a download of an update, and the links of About in the center (#706).
- 2027-01-01, requested by the owner: a button in the bar closes and opens the file list in a window of every width (#710).
- 2027-01-01, approved: Options in groups of rows, with **One column** as a switch in it and not in the menu (#712).
- 2027-01-01, approved: the start screen finds the projects and has a search, and a half takes a dropped file or folder (#715). It replaces **Open project**.
- 2027-01-01, approved: a review without a mode: a box for each file, one button for the next step, and **Findings** as a tab beside **Files** (#717). It replaces **Review** in the bar, the bar below the comparison and the panel of the findings.
- 2027-01-01, approved: an icon for the actions of the bar, the menu, the filter, the start screen and the card of a finding (#719).
- 2027-01-01, approved: **What's new** as a page with the changes of each version, which opens by itself after an update (#720).
- 2027-01-01, approved: a ring at the end of the row for a reviewed file. It replaces the box before the name.
- 2027-01-01, approved: the file list with a heading for each folder, the reviewed files folded at the end, the progress in the **Files** tab, the filter in the search and an edge to drag. It replaces the flat list.
- 2027-01-01, approved: one Settings page with its parts at the side. It replaces **Options** and the sections of **Settings** (#731).
- 2027-01-01, approved: shortcuts that a person can change in Settings, with one cap for each key, and the keys at the end of the rows of the menu (#733).
- 2027-01-02, approved: one bar for the project and its versions and one for the open file, a button of the review that stays in its place, **Copy findings** and **Export** at the end of **Findings**, and the encoding shows only when it is not UTF-8. It replaces the sources above the two sides and the progress in the **Files** tab.
- 2027-01-02, approved: the start screen is a column in the center, and the first file opens at once.
- 2027-01-02, approved: wrapped lines keep their indent, with a switch in **Settings**. A screen reader gets the same text, which can break at other places.
- 2027-01-02, proposed: a pencil on the card of a finding opens it in the form of a new one, which then has **Delete**.
- 2027-01-02, approved: no top bar, the project above the file list, and each version above its side (#773). It replaces the bar for the project and its versions of the same day. Rejected with it: an almost empty top bar, and one control for both versions in the middle.
- 2027-01-02, approved: a line above the file list has the number of the files that the filter hides, and shows them (#774).
- 2026-12-28, rejected: the denser mockups of the same day, with more hierarchy in the bar.
- 2026-12-28, superseded: the direction of 2026-12-08, with every action in the toolbar.
