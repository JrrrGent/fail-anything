import { readFile, writeFile } from 'node:fs/promises';

const orders: number[] = JSON.parse(await readFile('orders.json', 'utf8'));
const total = orders.reduce((sum, amount) => sum + amount, 0);

try {
  await writeFile('total.json', JSON.stringify(total));
} catch (error) {
  // Deliberate bug. The failed promise is handled, but the file is damaged.
  console.error((error as NodeJS.ErrnoException).code);
}
