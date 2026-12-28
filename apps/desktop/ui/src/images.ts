/** One version of an image, as Rust read it. */
export interface Picture {
  width: number;
  height: number;
  bytes: number;
  /** The file as a `data:` URL. Null for an image that is too large to show. */
  url: string | null;
}

const count = (n: number): string => n.toLocaleString("en-US");

/** The caption of a side: its name, and the size of its image. */
export function imageFacts(side: "Base" | "Head", image: Picture | null): string {
  if (image === null) return `${side}: no image`;
  return `${side}: ${count(image.width)} × ${count(image.height)} pixels, ${count(image.bytes)} bytes`;
}

function showImage(side: "Base" | "Head", image: Picture | null): void {
  const id = `image-${side.toLowerCase()}`;
  const facts = document.getElementById(`${id}-facts`);
  const picture = document.getElementById(id) as HTMLImageElement | null;
  const why = document.getElementById(`${id}-why`);
  if (!facts || !picture || !why) return;
  facts.textContent = imageFacts(side, image);
  const url = image?.url ?? null;
  picture.hidden = url === null;
  picture.alt = `${side} image`;
  why.hidden = image === null || url !== null;
  why.textContent = why.hidden ? "" : "This image is too large to show.";
  picture.onerror = () => {
    picture.hidden = true;
    why.hidden = false;
    why.textContent = "This image cannot be shown: its data is damaged.";
  };
  if (url === null) picture.removeAttribute("src");
  else picture.src = url;
}

/** Show both versions of an image. With null, the page has no image and keeps none. */
export function showImages(images: [Picture | null, Picture | null] | null): void {
  const box = document.getElementById("images");
  if (box) box.hidden = images === null;
  showImage("Base", images?.[0] ?? null);
  showImage("Head", images?.[1] ?? null);
}
