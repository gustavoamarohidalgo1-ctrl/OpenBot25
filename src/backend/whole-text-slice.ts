export function wholeTextSlice(text: string, limit: number): string {
  const cut = text.slice(0, limit);
  return /[\ud800-\udbff]$/u.test(cut) ? cut.slice(0, -1) : cut;
}

export function wholeTextTail(text: string, limit: number): string {
  const cut = text.slice(-limit);
  return /^[\udc00-\udfff]/u.test(cut) ? cut.slice(1) : cut;
}
