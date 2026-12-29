"""Save folder inventory and ZIP backups."""

import zipfile
import zlib
from datetime import datetime

from .model import LOCAL

FOLDERS = ("saves", "storage")
BACKUPS = LOCAL / "backups"


def inventory(source):
    """Return (modified, path, size) for each file, newest first, and the save entries."""
    files, slots = [], set()
    for folder in FOLDERS:
        root = source / folder
        if root.is_symlink():
            continue
        for path in root.rglob("*"):
            try:
                if path.is_file() and not path.is_symlink():
                    stat = path.stat()
                    files.append((stat.st_mtime, path, stat.st_size))
                    slots.update(
                        part.split("~")[0] for part in path.relative_to(root).parts if part.startswith("SARC")
                    )
            except OSError:
                continue
    return sorted(files, reverse=True), sorted(slots)


def back_up(source, prefix, folder=None):
    """Archive a save folder. Returns None when there is nothing to archive."""
    files = [path for _, path, _ in inventory(source)[0]]
    if not files:
        return None
    folder = folder or BACKUPS
    folder.mkdir(parents=True, exist_ok=True)
    target = folder / f"{prefix}-{datetime.now():%Y%m%d-%H%M%S-%f}.zip"
    try:
        with zipfile.ZipFile(target, "x", zipfile.ZIP_DEFLATED) as archive:
            for path in files:
                archive.write(path, path.relative_to(source))
    except OSError:
        target.unlink(missing_ok=True)
        raise
    return target


def backups(folder=None):
    found = []
    for path in (folder or BACKUPS).glob("*.zip"):
        try:
            if path.is_file() and not path.is_symlink():
                stat = path.stat()
                found.append((stat.st_mtime, path, stat.st_size))
        except OSError:
            continue
    return sorted(found, reverse=True)


def verify(path):
    """Return whether every file in the archive can be read back, and a description."""
    try:
        with zipfile.ZipFile(path) as archive:
            count = sum(not entry.is_dir() for entry in archive.infolist())
            if not count or archive.testzip() is not None:
                return False, "Empty or damaged"
            return True, f"All {count} files are intact"
    except (OSError, zipfile.BadZipFile, RuntimeError, EOFError, zlib.error):
        return False, "Cannot be read"
