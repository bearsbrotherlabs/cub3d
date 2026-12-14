const commands: readonly string[] = [
  "cub3d inspect model.glb --json",
  "cub3d sheet model.glb --out sheet.png",
];

const output = document.querySelector<HTMLElement>("#commands");
if (output) output.textContent = commands.join("\n");
