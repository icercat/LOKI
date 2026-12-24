// Two made-up screens, drawn so that the page needs no picture of a real one.

const SIZE = { width: 1_280, height: 720 };
const LINE = 34;

const CODE = [
  ["#8b93a7", "fn total(beds: &[u32]) -> u32 {"],
  ["#d6dae3", "    let mut sum = 0;"],
  ["#d6dae3", "    for bed in 1..beds.len() {"],
  ["#d6dae3", "        sum += beds[bed];"],
  ["#d6dae3", "    }"],
  ["#d6dae3", "    sum"],
  ["#8b93a7", "}"],
] as const;

const OUTPUT = [
  ["#f0716b", "test adds_up ... FAILED"],
  ["#d6dae3", "  left: 2"],
  ["#d6dae3", " right: 1"],
] as const;

type Lines = readonly (readonly [color: string, text: string])[];

function write(pen: CanvasRenderingContext2D, lines: Lines, x: number, y: number): void {
  pen.font = "22px ui-monospace, Consolas, monospace";
  lines.forEach(([color, text], index) => {
    pen.fillStyle = color;
    pen.fillText(text, x, y + index * LINE);
  });
}

function editor(pen: CanvasRenderingContext2D): void {
  pen.fillStyle = "#20242d";
  pen.fillRect(0, 0, SIZE.width, SIZE.height);
  pen.fillStyle = "#171a21";
  pen.fillRect(0, 0, 230, SIZE.height);
  pen.fillRect(230, 440, SIZE.width, 280);
  write(pen, [["#8b93a7", "src"], ["#d6dae3", "  garden.rs"], ["#8b93a7", "  main.rs"]], 28, 60);
  write(pen, CODE, 270, 70);
  write(pen, OUTPUT, 270, 500);
}

function notes(pen: CanvasRenderingContext2D): void {
  pen.fillStyle = "#e9e6df";
  pen.fillRect(0, 0, SIZE.width, SIZE.height);
  pen.fillStyle = "#ffffff";
  pen.fillRect(240, 70, 800, 580);
  write(pen, [["#2b2b2b", "春天要種的"], ["#666666", "番茄 6 株"], ["#666666", "羅勒 4 株"]], 300, 150);
}

function drawn(draw: (pen: CanvasRenderingContext2D) => void): string {
  const canvas = Object.assign(document.createElement("canvas"), SIZE);
  const pen = canvas.getContext("2d");
  if (!pen) throw new Error("no canvas");
  draw(pen);
  return canvas.toDataURL("image/jpeg", 0.85).split(",")[1] ?? "";
}

export const screens = (): string[] => [editor, notes].map(drawn);
