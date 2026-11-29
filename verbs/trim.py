"""Remove installed verb files whose headwords are absent from the manifest."""

from pathlib import Path


if __name__ == "__main__":
    manifest = set(Path("manifest.txt").read_text(encoding="utf-8").split())
    for entry in sorted(Path("database").glob("*.json")):
        if entry.is_file() and entry.stem not in manifest:
            entry.unlink()
            print(f"Removed {entry}")
