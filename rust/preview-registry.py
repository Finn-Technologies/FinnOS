"""Print a development catalogue for a staging directory. Never install it implicitly."""
import argparse
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Absolute binary directory in the guest")
    parser.add_argument("--sdk", action="store_true", help="Use staged SDK app binaries")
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
        if app == "elaris":
            print(line)
            continue
        if args.sdk:
            print(" | ".join([app, name, icon, str(directory / f"finn-{app}"), note]))
            continue
        if app == "calculator":
            command = str(directory / "finn-calculator")
        elif app == "settings":
            command = str(directory / "finn-settings-rs")
        else:
            command = f"{directory / 'finn-desktop-rs'} {app}"
        print(" | ".join([app, name, icon, command, name + " (Rust preview)"]))


if __name__ == "__main__":
    main()
