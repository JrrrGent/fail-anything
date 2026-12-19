"""A deliberately fragile batch import. Only run with disposable sample data."""
import json
from pathlib import Path

orders = json.loads(Path("orders.json").read_text(encoding="utf-8"))
summary = {"orders": len(orders), "cents": sum(order["cents"] for order in orders)}
try:
    Path("totals.json").write_text(json.dumps(summary), encoding="utf-8")
except OSError:
    # Bug: the old totals may have been truncated before the exception.
    print("Keeping previous totals")
else:
    print("Imported", len(orders), "orders")
