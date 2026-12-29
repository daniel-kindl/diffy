---
name: Diffy website
description: The page is a comparison. The left half is before, the right half is after.
# Each value comes from src/styles/global.css.
colors:
  before: '#0E0E11'
  after: '#5B3DF5'
  surface: '#202024'
  text: '#F4F4F6'
  muted: '#A6A6B2'
  ink: '#17171C'
  pink: '#FFD1F0'
typography:
  display:
    fontFamily: 'Schibsted Grotesk, sans-serif'
    fontWeight: 800
  body:
    fontFamily: 'Schibsted Grotesk, sans-serif'
    fontSize: 18px
  mono:
    fontFamily: 'Martian Mono, monospace'
---

# Design of the website

The page sells Diffy to a person who works with AI agents.

## The comparison

- A line in the middle of the window divides the page. The left half is dark: the problem that the visitor knows. The right half has the violet of the logo: what Diffy does about it.
- The pictures of the app cross the line, so that the Before and the After of the app are on the halves of the page.
- The first pictures tell one story: an agent makes a mistake in line 14, a finding catches it, and the fix lands.
- On a phone each before is above its after.
- The list items have `−` and `+`, so the color is never the only sign.

## Text

- A headline stands alone, with no supporting sentence. Plain facts are only in the lists.
- A left headline names the problem in the words of the visitor. The right headline answers it.
- Claim only what Diffy does. There are no users or numbers to quote.

## Pictures

- Show the real window of the latest release in the dark theme. Never draw the app or a picture for it.
- The AppImage ignores `GTK_THEME`. Start it with `APPIMAGE_GTK_THEME=Adwaita:dark`.
- Crop the Before and the After to the same width, so that their lines are level.
- The two images are the old and the new logo of Diffy, from the history of the repository.
- `node tools/social.ts` makes the picture of a shared link from the built page.

## Motion

- The violet half opens from the right when the page loads, and the fix lands once. Nothing moves with reduced motion.

## Decision log

- 2026-12-28, approved: the page is a comparison, in dark, with the violet of the logo.
- 2026-12-28, approved: "Merge and hope." and "Merge and know." at the end.
- 2026-12-28, rejected: a drawn picture of a product as the example of an image.
- 2026-12-28, rejected: a light page.
- 2026-12-28, rejected: a page that is a folded sheet, and a page of removed and added lines.
