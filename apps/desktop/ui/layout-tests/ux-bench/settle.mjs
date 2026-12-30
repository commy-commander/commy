function answered(page, most) {
  let timer;
  const late = new Promise(done => { timer = setTimeout(done, most); });
  const frame = page.evaluate(() => new Promise(done => requestAnimationFrame(() => done()))).catch(() => {});
  return Promise.race([frame, late]).finally(() => clearTimeout(timer));
}

export async function settle(page, { quiet = 5000, slow = 1000, most = 120000, pause = 250 } = {}) {
  const start = Date.now();
  let calm = 0;
  let longest = 0;
  while (calm < quiet && Date.now() - start < most) {
    const before = Date.now();
    await answered(page, 30000);
    const took = Date.now() - before;
    if (took >= slow) {
      calm = 0;
      longest = Math.max(longest, took);
    } else {
      await new Promise(done => setTimeout(done, pause));
      calm += Date.now() - before;
    }
  }
  return { settledMs: Date.now() - start, longestStallMs: longest };
}

export async function messagesStill(page, most = 1500) {
  await page.evaluate(most => new Promise(done => {
    const until = performance.now() + most;
    const look = () => (document.querySelector(".messages.nudge") && performance.now() < until ? requestAnimationFrame(look) : done());
    look();
  }), most);
}
