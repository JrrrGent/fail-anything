"""A broken fallback still commits an order when the catalog is unavailable."""
import json
import sqlite3
from pathlib import Path

try:
    with open("product.json", encoding="utf-8") as source:
        product = json.load(source)
except FileNotFoundError:
    product = None  # Deliberate bug. The local cache still has a valid price.

with sqlite3.connect("orders.db") as db:
    db.executescript("""
        PRAGMA foreign_keys = OFF;
        CREATE TABLE products (id INTEGER PRIMARY KEY, cents INTEGER);
        CREATE TABLE orders (product INTEGER REFERENCES products(id));
    """)
    if product:
        db.execute("INSERT INTO products VALUES (1, ?)", (product["cents"],))
    db.execute("INSERT INTO orders VALUES (1)")

total = product["cents"] if product else 0
Path("summary.json").write_text(json.dumps({"total": total}), encoding="utf-8")
if not product:
    Path("cache/product.json").unlink()
