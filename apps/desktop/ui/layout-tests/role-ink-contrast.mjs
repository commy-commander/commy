export const ROLE_COLOURS = ["ffe066", "a8f0c8", "ffffff", "e5487f", "3fbf7f", "5865f2", "1f1a40", "8b0000", "9b59b6"];

export async function measureRoleInk(page) {
  return page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const paint = canvas.getContext("2d", { willReadFrequently: true });
    const solid = layers => {
      paint.clearRect(0, 0, 1, 1);
      for (const layer of layers) {
        paint.fillStyle = "#000";
        paint.fillStyle = layer;
        paint.fillRect(0, 0, 1, 1);
      }
      return [...paint.getImageData(0, 0, 1, 1).data.slice(0, 3)];
    };
    const luminance = rgb => {
      const [r, g, b] = rgb.map(v => v / 255).map(v => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const backdrop = node => {
      const layers = [];
      for (let at = node; at; at = at.parentElement) {
        const fill = getComputedStyle(at).backgroundColor;
        if (fill && fill !== "rgba(0, 0, 0, 0)" && fill !== "transparent") layers.unshift(fill);
      }
      layers.unshift(getComputedStyle(document.body).backgroundColor || "#000");
      return solid(layers);
    };
    const ratio = node => {
      const back = backdrop(node);
      const ink = solid([`rgb(${back.join(",")})`, getComputedStyle(node).color]);
      const [hi, lo] = [luminance(ink), luminance(back)].sort((a, b) => b - a);
      return +((hi + 0.05) / (lo + 0.05)).toFixed(2);
    };
    const report = [];
    for (const node of document.querySelectorAll("#member-list .member .role-ink, #member-list .role-ink")) {
      if (node.closest(".member") && node.dataset.testColour) report.push({ where: "member list", colour: node.dataset.testColour, ratio: ratio(node) });
    }
    for (const node of document.querySelectorAll("[data-test-colour]")) report.push({ where: node.dataset.testWhere, colour: node.dataset.testColour, ratio: ratio(node) });
    return report;
  });
}
