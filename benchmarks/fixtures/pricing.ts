export type Line = { unitCents: number; quantity: number };

export function invoice(lines: readonly Line[], discountBps = 0): number {
  const subtotal = lines.reduce((sum, line) => sum + line.unitCents * line.quantity, 0);
  return Math.round(subtotal * (10000 - discountBps) / 10000);
}
