// The icons of the page: each one is a symbol at the top of index.html.

const SVG = "http://www.w3.org/2000/svg";

/** An icon for a control that the page makes. The control needs its own name. */
export function icon(name: string): SVGElement {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", `#i-${name}`);
  svg.append(use);
  return svg;
}
