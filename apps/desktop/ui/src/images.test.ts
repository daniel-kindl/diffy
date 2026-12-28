import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { imageFacts, showImages, type Picture } from "./images";

const PICTURE: Picture = { size: [1200, 30], bytes: 45678, url: "data:image/png;base64,AA==" };
const OTHER: Picture = { size: [2, 3], bytes: 24, url: "data:image/png;base64,BB==" };

class Part {
  hidden = false;
  textContent = "";
  alt = "";
  src = "";
  naturalWidth = 10;
  naturalHeight = 10;
  children: Part[] = [];
  onload: () => void = () => undefined;
  onerror: () => void = () => undefined;
  removeAttribute(): void {
    this.src = "";
  }
  replaceChildren(...children: Part[]): void {
    this.children = children;
  }
}

let parts: Map<string, Part>;
let made: Part[];
const part = (id: string): Part => {
  const found = parts.get(id);
  if (!found) throw new Error(id);
  return found;
};
const request = (at: number): Part => {
  const found = made.at(at);
  if (!found) throw new Error(`no image ${String(at)}`);
  return found;
};

beforeEach(() => {
  const ids = ["images"];
  for (const side of ["base", "head"])
    ids.push(`image-${side}`, `image-${side}-facts`, `image-${side}-why`);
  parts = new Map(ids.map((id) => [id, new Part()]));
  made = [];
  vi.stubGlobal("document", {
    getElementById: (id: string) => parts.get(id) ?? null,
    createElement: () => {
      made.push(new Part());
      return request(-1);
    },
  });
  showImages(null);
});
afterEach(() => vi.unstubAllGlobals());

describe("showImages", () => {
  it("names the side and the size of each image", () => {
    expect(imageFacts("Before", PICTURE)).toBe("Before: 1,200 × 30 pixels, 45,678 bytes");
    expect(imageFacts("Before", { ...PICTURE, size: null })).toBe("Before: 45,678 bytes");
    expect(imageFacts("After", null)).toBe("After: no image");
  });

  it("shows both versions, and a side with no file", () => {
    showImages([null, PICTURE]);
    expect(part("images").hidden).toBe(false);
    request(0).onload();
    expect(part("image-base").children).toEqual([]);
    expect(part("image-base-why").hidden).toBe(true);
    expect(part("image-head").children).toEqual([request(0)]);
    expect(request(0).src).toBe(PICTURE.url);
    expect(request(0).alt).toBe("After image");
  });

  it("says why an image does not show, and shows the next one", () => {
    showImages([
      { ...PICTURE, url: null },
      { ...PICTURE, size: null, url: null },
    ]);
    expect(part("image-base-why").textContent).toBe("This image is too large to show.");
    expect(part("image-head-why").textContent).toBe("No image can be read from this version.");
    expect(made).toEqual([]);
    showImages([null, OTHER]);
    request(0).onerror();
    expect(part("image-head").children).toEqual([]);
    expect(part("image-head-why").hidden).toBe(false);
    expect(part("image-head-why").textContent).toBe("This image cannot be decoded.");
    // The same file again is a new try.
    showImages([null, OTHER]);
    expect(part("image-head-why").hidden).toBe(true);
    request(1).onload();
    expect(part("image-head").children).toEqual([request(1)]);
  });

  it("does not show a picture that is larger than its header says", () => {
    showImages([null, OTHER]);
    request(0).naturalWidth = request(0).naturalHeight = 8001;
    request(0).onload();
    expect(part("image-head").children).toEqual([]);
    expect(request(0).src).toBe("");
    expect(part("image-head-why").textContent).toBe("This image is too large to show.");
  });

  it("never shows an earlier image or its error with the facts of the next one", () => {
    showImages([null, PICTURE]);
    request(0).onload();
    showImages([null, OTHER]);
    expect(part("image-head-facts").textContent).toBe("After: 2 × 3 pixels, 24 bytes");
    expect(part("image-head").children).toEqual([]);
    request(0).onload();
    request(0).onerror();
    expect(part("image-head").children).toEqual([]);
    expect(part("image-head-why").hidden).toBe(true);
    request(1).onload();
    expect(part("image-head").children).toEqual([request(1)]);
  });

  it("keeps the picture when the same file shows again", () => {
    showImages([null, PICTURE]);
    request(0).onload();
    showImages([null, PICTURE]);
    expect(part("image-head").children).toEqual([request(0)]);
    expect(made.length).toBe(1);
  });

  it("keeps no image for the next file", () => {
    showImages([PICTURE, PICTURE]);
    request(0).onload();
    showImages(null);
    request(1).onload();
    expect(part("images").hidden).toBe(true);
    expect(part("image-base").children.length + part("image-head").children.length).toBe(0);
  });
});
