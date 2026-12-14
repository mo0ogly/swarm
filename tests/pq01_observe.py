"""Read a cold synthetic enrollment head under Landlock, never a live database."""
import json
import os
from pathlib import Path
import sqlite3
import sys


def observe(path):
    """Refuse writable files, hot SQLite sidecars or an incomplete event prefix."""
    if not path.is_absolute() or path.is_symlink() or not path.is_file():
        raise ValueError("observer needs a regular absolute path")
    try:
        fd = os.open(path, os.O_WRONLY)
    except PermissionError:
        pass
    else:
        os.close(fd)
        raise ValueError("observer could write the authority")
    for suffix in ("-wal", "-shm", "-journal"):
        if os.path.lexists(str(path) + suffix):
            raise ValueError("observation requires a closed journal")
    db = sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)
    try:
        sequence, digest = db.execute("SELECT sequence,digest FROM enrollment_meta").fetchone()
        events = db.execute("SELECT sequence FROM enrollment_events ORDER BY sequence").fetchall()
        if events != [(i + 1,) for i in range(sequence)]:
            raise ValueError("missing event")
        return {"sequence": sequence, "digest": digest, "write_denied": True}
    finally:
        db.close()


if __name__ == "__main__":
    print(json.dumps(observe(Path(sys.argv[1]))))
