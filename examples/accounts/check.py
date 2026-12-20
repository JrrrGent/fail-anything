"""A healthy database file can still contain an incomplete transfer."""
import sqlite3
from pathlib import Path

assert Path("accounts.db").is_file()
with sqlite3.connect("file:accounts.db?mode=ro", uri=True) as db:
    assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
    assert db.execute("SELECT SUM(balance) FROM accounts").fetchone() == (100,)
