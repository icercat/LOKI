const FILES = import.meta.glob<string>("./photos/*.jpg", { query: "?inline", import: "default" });

/** Sites that do not exist, each with a mark of its own. */
const SITES: Record<string, [string, string]> = {
  "example.com": ["楓", "#b8432f"],
  "travel.example.org": ["旅", "#2b5f8a"],
  "notes.example.net": ["茶", "#5b7a3a"],
};

function iconFor(site: string) {
  const [letter, color] = SITES[site] ?? [];
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 64;
  const pen = canvas.getContext("2d");
  if (!letter || !color || !pen) return null;
  pen.fillStyle = color;
  pen.fillRect(0, 0, 64, 64);
  pen.fillStyle = "#fff";
  pen.font = "600 42px sans-serif";
  pen.textAlign = "center";
  pen.textBaseline = "middle";
  pen.fillText(letter, 32, 35);
  const data = canvas.toDataURL("image/png").split(",")[1] ?? "";
  return { media_type: "image/png", data, width: 64, height: 64 };
}

/** A picture that ships with the demo, by the id its script gives it. */
export async function pictureFor(src: string) {
  if (src.startsWith("icon:")) return iconFor(src.slice(5));
  const load = FILES[`./photos/${src.replace(/^web:/, "")}.jpg`];
  if (!load) return null;
  const url = await load();
  const image = new Image();
  image.src = url;
  await image.decode();
  const data = url.slice(url.indexOf(",") + 1);
  return { media_type: "image/jpeg", data, width: image.naturalWidth, height: image.naturalHeight };
}
