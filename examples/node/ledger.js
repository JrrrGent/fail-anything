import { readFileSync, writeFileSync } from 'node:fs';

const orders = JSON.parse(readFileSync('orders.json', 'utf8'));
const total = orders.reduce((sum, amount) => sum + amount, 0);

try {
  writeFileSync('total.json', JSON.stringify(total));
} catch (error) {
  // Deliberate bug. Logging the error leaves a truncated total on disk.
  console.error(error.code);
}
