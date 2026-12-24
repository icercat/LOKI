const FILES = import.meta.glob<string>("./photos/*.jpg", { query: "?inline", import: "default" });

/** A picture that ships with the demo, by the id its script gives it. */
export async function pictureFor(src: string) {
  const load = FILES[`./photos/${src.replace(/^web:/, "")}.jpg`];
  if (!load) return null;
  const url = await load();
  const image = new Image();
  image.src = url;
  await image.decode();
  const data = url.slice(url.indexOf(",") + 1);
  return { media_type: "image/jpeg", data, width: image.naturalWidth, height: image.naturalHeight };
}
