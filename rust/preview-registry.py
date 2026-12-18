"""Print a development catalogue for a staging directory. Never install it implicitly."""
import argparse
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Absolute binary directory in the guest")
    parser.add_argument("--browser", action="store_true", help="Include the optional WebKit build")
    args = parser.parse_args()
    directory = args.directory
    if not directory.is_absolute() or any(
        c not in "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_/."
        for c in str(directory)
    ):
        parser.error("Use an absolute directory without special characters")
    catalogue = Path(__file__).resolve().parents[1] / "assets" / "apps.registry"
    for line in catalogue.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        app, name, icon, _, note = map(str.strip, line.split("|"))
        if app == "flourish" and not args.browser:
            continue
        if app == "settings":
            command = str(directory / "finn-settings-rs")
        else:
            command = f"{directory / 'finn-desktop-rs'} {app}"
        print(" | ".join([app, name, icon, command, name + " (Rust preview)"]))


if __name__ == "__main__":
    main()
