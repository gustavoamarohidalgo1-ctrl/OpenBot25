export async function later<Value>(milliseconds: number, run: () => Value): Promise<Awaited<Value>> {
  const real = Date.now;
  Date.now = () => real() + milliseconds;
  try {
    return await run();
  } finally {
    Date.now = real;
  }
}
