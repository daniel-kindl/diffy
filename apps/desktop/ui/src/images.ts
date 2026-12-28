/** One version of an image, as Rust read it. */
export interface Picture {
  /** The width and the height. Null when no image can be read. */
  size: [number, number] | null;
  bytes: number;
  /** The file as a `data:` URL. Null for an image that Diffy does not show. */
  url: string | null;
}

type Side = "Before" | "After";
const ID: Record<Side, string> = { Before: "image-base", After: "image-head" };

/** The limit of Rust (`MAX_IMAGE_PIXELS`), for a file whose header the web view reads
 * in another way. It knows the size before it decodes the picture. */
const MAX_PIXELS = 64_000_000;
const TOO_LARGE = "This image is too large to show.";

const count = (n: number): string => n.toLocaleString("en-US");

/** The caption of a side: its name, and the size of its image. */
export function imageFacts(side: Side, image: Picture | null): string {
  if (image === null) return `${side}: no image`;
  const bytes = `${count(image.bytes)} bytes`;
  if (image.size === null) return `${side}: ${bytes}`;
  const [width, height] = image.size;
  return `${side}: ${count(width)} × ${count(height)} pixels, ${bytes}`;
}

// The image that each side waits for or shows. An answer of an older one is late.
const current: Record<Side, HTMLImageElement | null> = { Before: null, After: null };

function showImage(side: Side, image: Picture | null): void {
  const id = ID[side];
  const facts = document.getElementById(`${id}-facts`);
  const place = document.getElementById(id);
  const why = document.getElementById(`${id}-why`);
  if (!facts || !place || !why) return;
  const say = (reason: string): void => {
    why.textContent = reason;
    why.hidden = reason === "";
  };
  facts.textContent = imageFacts(side, image);
  // The same file again, for example after a change of a view option.
  if (image?.url && current[side]?.src === image.url) return;
  // A new element for each image: a used one shows its old picture until the new
  // one is there.
  place.replaceChildren();
  current[side] = null;
  say("");
  if (image === null) return;
  if (image.url === null) {
    say(image.size === null ? "No image can be read from this version." : TOO_LARGE);
    return;
  }
  const picture = document.createElement("img");
  current[side] = picture;
  picture.alt = `${side} image`;
  picture.onload = () => {
    if (current[side] !== picture) return;
    if (picture.naturalWidth * picture.naturalHeight > MAX_PIXELS) {
      picture.removeAttribute("src");
      current[side] = null;
      say(TOO_LARGE);
      return;
    }
    place.replaceChildren(picture);
  };
  picture.onerror = () => {
    if (current[side] !== picture) return;
    // The next answer with the same file tries again.
    current[side] = null;
    say("This image cannot be decoded.");
  };
  picture.src = image.url;
}

/** Show both versions of an image. With null, the page has no image and keeps none. */
export function showImages(images: [Picture | null, Picture | null] | null): void {
  const box = document.getElementById("images");
  if (box) box.hidden = images === null;
  showImage("Before", images?.[0] ?? null);
  showImage("After", images?.[1] ?? null);
}
