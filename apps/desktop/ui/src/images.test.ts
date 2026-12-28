import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { imageFacts, showImages, type Picture } from "./images";

const PICTURE: Picture = {
  width: 1200,
  height: 30,
  bytes: 45678,
  url: "data:image/png;base64,AA==",
};

class Part {
  hidden = false;
  textContent = "";
  alt = "";
  src = "";
  onerror: () => void = () => undefined;
  removeAttribute(): void {
    this.src = "";
  }
}

let parts: Map<string, Part>;
const part = (id: string): Part => {
  const found = parts.get(id);
  if (!found) throw new Error(id);
  return found;
};

beforeEach(() => {
  const ids = ["images"];
  for (const side of ["base", "head"])
    ids.push(`image-${side}`, `image-${side}-facts`, `image-${side}-why`);
  parts = new Map(ids.map((id) => [id, new Part()]));
  vi.stubGlobal("document", { getElementById: (id: string) => parts.get(id) ?? null });
});
afterEach(() => vi.unstubAllGlobals());

describe("showImages", () => {
  it("names the side and the size of each image", () => {
    expect(imageFacts("Base", PICTURE)).toBe("Base: 1,200 × 30 pixels, 45,678 bytes");
    expect(imageFacts("Head", null)).toBe("Head: no image");
  });

  it("shows both versions, and a side with no file", () => {
    showImages([null, PICTURE]);
    expect(part("images").hidden).toBe(false);
    expect(part("image-base").hidden).toBe(true);
    expect(part("image-base-why").hidden).toBe(true);
    expect(part("image-head").hidden).toBe(false);
    expect(part("image-head").src).toBe(PICTURE.url);
    expect(part("image-head").alt).toBe("Head image");
  });

  it("says why an image does not show", () => {
    showImages([{ ...PICTURE, url: null }, PICTURE]);
    expect(part("image-base").hidden).toBe(true);
    expect(part("image-base-why").textContent).toBe("This image is too large to show.");
    part("image-head").onerror();
    expect(part("image-head").hidden).toBe(true);
    expect(part("image-head-why").hidden).toBe(false);
    expect(part("image-head-why").textContent).toContain("damaged");
    // The next image shows again.
    showImages([PICTURE, PICTURE]);
    expect(part("image-head").hidden).toBe(false);
    expect(part("image-head-why").hidden).toBe(true);
  });

  it("keeps no image for the next file", () => {
    showImages([PICTURE, PICTURE]);
    showImages(null);
    expect(part("images").hidden).toBe(true);
    expect(part("image-base").src + part("image-head").src).toBe("");
  });
});
