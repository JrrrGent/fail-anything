"""Broken recovery example. A transfer is committed in two separate steps."""
import sqlite3

with sqlite3.connect("accounts.db") as db:
    db.execute("CREATE TABLE accounts (name TEXT PRIMARY KEY, balance INTEGER)")
    db.executemany("INSERT INTO accounts VALUES (?, ?)", [("Ada", 100), ("Bob", 0)])
    db.execute("UPDATE accounts SET balance = balance - 25 WHERE name = 'Ada'")
    db.commit()
    try:
        with open("receipt.txt", "w") as receipt:
            receipt.write("Ada paid Bob 25")
    except OSError:
        pass
    else:
        db.execute("UPDATE accounts SET balance = balance + 25 WHERE name = 'Bob'")
