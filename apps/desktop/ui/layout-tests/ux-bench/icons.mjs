export function tabIconProblems(page) {
  return page.evaluate(async () => {
    const links = [...document.querySelectorAll('link[rel~="icon"], link[rel~="apple-touch-icon"]')];
    const kinds = links.map(link => link.relList.contains("apple-touch-icon") ? "touch" : "tab");
    const problems = [];
    if (!kinds.includes("tab")) problems.push("the page names no tab icon");
    if (!kinds.includes("touch")) problems.push("the page names no Home Screen icon");
    const draw = blob => new Promise(done => {
      const image = new Image();
      const url = URL.createObjectURL(blob);
      image.onload = () => { URL.revokeObjectURL(url); done({ width: image.naturalWidth, height: image.naturalHeight }); };
      image.onerror = () => { URL.revokeObjectURL(url); done(null); };
      image.src = url;
    });
    for (const [index, link] of links.entries()) {
      const name = link.getAttribute("href");
      const answer = await fetch(link.href, { cache: "no-store" }).catch(() => null);
      if (!answer || !answer.ok) {
        problems.push(`${name} did not load (${answer ? answer.status : "no answer"})`);
        continue;
      }
      const type = answer.headers.get("content-type") || "";
      if (!type.startsWith("image/")) problems.push(`${name} came back as ${type || "no type"}, not a picture`);
      const size = await draw(await answer.blob());
      if (!size) {
        problems.push(`${name} is not a picture the browser can draw`);
        continue;
      }
      const said = link.sizes && link.sizes.value;
      if (said && said !== "any" && said !== `${size.width}x${size.height}`) problems.push(`${name} says ${said} but is ${size.width}x${size.height}`);
      if (kinds[index] === "touch" && size.width < 180) problems.push(`${name} is ${size.width} px wide, the Home Screen needs 180`);
    }
    return problems;
  });
}
