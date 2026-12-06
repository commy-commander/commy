export async function runAtOnce(items, workers, work) {
  const results = new Array(items.length);
  let next = 0;
  const worker = async () => {
    while (next < items.length) {
      const at = next++;
      results[at] = await work(items[at], at);
    }
  };
  const count = Math.max(1, Math.min(workers, items.length));
  await Promise.all(Array.from({ length: count }, worker));
  return results;
}

export function workerCount(text) {
  const count = Number(text);
  if (!Number.isInteger(count) || count < 1) throw new Error(`--workers takes a whole number of 1 or more, not ${text}`);
  return count;
}
