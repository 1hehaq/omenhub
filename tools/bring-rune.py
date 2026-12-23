#!/usr/bin/env python3
"""Copies the parts of Rune that omenhub is built from into `rune/`.

Rune is the toolkit that draws the window. The project holds its own copy of it, so building omenhub
needs nothing from the network. Nobody has to run this to build omenhub. It is for moving to a newer
Rune:

    git clone https://github.com/anomalyco/rune /somewhere/rune
    git -C /somewhere/rune checkout <commit>
    tools/bring-rune.py /somewhere/rune

The compiler first checks omenhub against the whole checkout. That shows which files it reads and
which crates and features are in use. Exactly those files are copied, unchanged, and every
`Cargo.toml` is written anew with only those crates and features in it. Then omenhub is checked
against the copy, without a network and without anything Cargo has downloaded before. Both times
the same crates with the same features have to read the same files.

It takes some minutes and about 3 GB in the folder for temporary files (set TMPDIR to choose it).
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

PROJECT = Path(__file__).resolve().parent.parent
HOME = "https://github.com/anomalyco/rune"

# Everything anybody builds here, for work and for use: the tests and the pictures, and the programs.
PROFILES = [[], ["--release"]]
BUILDS = [["--workspace", "--all-targets", "--features", "omenhub/pictures"], ["--workspace"]]

# Read on a system with another C library than the one this script runs on. Alpine and some editions
# of Void use musl.
ALSO = {"libc": ["src/new/musl", "src/unix/linux_like/linux/musl"]}

LICENCE = re.compile(r"licen[cs]e|notice|copying|copyright|^ofl", re.IGNORECASE)


def fail(why):
    sys.exit(f"bring-rune: {why}")


def run(*command, **options):
    return subprocess.run([str(part) for part in command], check=True, text=True,
                          stdout=subprocess.PIPE, **options).stdout


def applies(target, host, system):
    """Whether dependencies for `target` are for this system. `system` is what `rustc --print cfg` says of it."""
    if not target.startswith("cfg("):
        return target == host
    words = re.findall(r'\w+\s*=\s*"[^"]*"|\w+|[(),]', target)

    def term():
        name = words.pop(0)
        if words[0] != "(":
            return re.sub(r"\s", "", name) in system
        inner = []
        while words.pop(0) != ")":
            if words[0] != ")":
                inner.append(term())
        return not inner[0] if name == "not" else any(inner) if name == "any" else all(inner)

    return term()


def workspace(folder, sources, rune):
    """omenhub's own `sources` next to the Rune in `rune`."""
    folder.mkdir()
    shutil.copy(sources / "Cargo.toml", folder)
    shutil.copytree(sources / "crates", folder / "crates")
    (folder / "rune").symlink_to(rune)
    return folder


class Reading:
    """What the compiler used while it checked omenhub in `folder`."""

    def __init__(self, folder, environment):
        self.folder = folder
        self.environment = {**os.environ, **environment}
        self.features = {}  # that are switched on in every crate, by its id; `outside` leaves out our own crates
        self.files = set()
        self.crossed = set()  # folders that a path goes through on its way elsewhere: `bits/../x86/one.rs`
        self.host = re.search(r"^host: (.*)$", run("rustc", "-vV"), re.MULTILINE)[1]
        self.system = set(run("rustc", "--print", "cfg").splitlines())
        scripts = {}
        with ThreadPoolExecutor() as pool:
            messages = [message for some in pool.map(self.check, PROFILES) for message in some]
        for message in messages:
            if message["reason"] == "compiler-artifact" and "custom-build" not in message["target"]["kind"]:
                self.features.setdefault(message["package_id"], set()).update(message["features"])
            elif message["reason"] == "build-script-executed":
                scripts[message["out_dir"]] = message["package_id"]
        self.metadata = json.loads(run("cargo", "metadata", "--quiet", "--format-version=1", "--filter-platform", self.host,
                                       "--features", "omenhub/pictures", cwd=self.folder, env=self.environment))
        self.packages = {package["id"]: package for package in self.metadata["packages"]}
        own = self.metadata["workspace_members"]
        self.outside = {package: features for package, features in self.features.items() if package not in own}
        self.compiled()
        for out, package in scripts.items():
            self.declared(Path(out).parent, Path(self.packages[package]["manifest_path"]).parent)

    def check(self, profile):
        """What Cargo says about every crate it checks. The compiler's complaints are among it."""
        messages = []
        environment = {**self.environment, "CARGO_TARGET_DIR": str(self.folder / "target" / "".join(profile))}
        for build in BUILDS:
            done = subprocess.run(["cargo", "check", "--quiet", "--message-format=json", *profile, *build], cwd=self.folder,
                                  env=environment, text=True, stdout=subprocess.PIPE)
            messages += [json.loads(line) for line in done.stdout.splitlines()]
            if done.returncode:
                sys.stderr.writelines(message["message"]["rendered"] for message in messages if message["reason"] == "compiler-message")
                fail("omenhub does not compile with it")
        return messages

    def compiled(self):
        """The compiler writes the files it read for a crate into a `.d` file, each once with a colon."""
        for notes in (self.folder / "target").rglob("*.d"):
            for line in notes.read_text().splitlines():
                if line.endswith(":") and not line.startswith("#"):
                    self.read(self.folder / line[:-1].replace("\\ ", " "))

    def declared(self, run, package):
        """Build scripts say themselves what they read. Newer Cargo keeps that at another place."""
        notes = next(path for path in (run / "output", run / "run/stdout") if path.exists())
        for name in re.findall(r"^cargo::?rerun-if-changed=(.*)$", notes.read_text(), re.MULTILINE):
            path = package / name
            for file in path.rglob("*") if path.is_dir() else [path]:
                self.read(file)

    def read(self, path):
        written, path = path, Path(os.path.normpath(path))
        if path.is_file() and not path.is_relative_to(self.folder / "target"):
            self.files.add(path)
            ways = [written.parents[len(written.parts) - 1 - i] for i, part in enumerate(written.parts) if part == ".."]
            self.crossed.update(Path(os.path.normpath(way)) for way in ways)

    def place(self, package):
        """The folder of a crate inside `rune/`."""
        folder = Path(self.packages[package]["manifest_path"]).parent
        rune = self.folder / "rune"
        return folder.relative_to(rune) if folder.is_relative_to(rune) else Path("third-party") / self.packages[package]["name"]

    def homes(self):
        """The folder of every crate from outside, and where it goes."""
        return {Path(self.packages[package]["manifest_path"]).parent: self.place(package) for package in self.outside}

    def places(self, paths):
        """Where files and folders from outside go inside `rune/`."""
        homes = self.homes()
        places = {}
        for path in paths:
            if path.is_relative_to(self.folder / "rune"):
                places[path.relative_to(self.folder / "rune")] = path
            elif not path.is_relative_to(self.folder):
                home = next((home for home in homes if path.is_relative_to(home)), None)
                if home is None:
                    fail(f"{path} belongs to no crate")
                places[homes[home] / path.relative_to(home)] = path
        return places

    def summary(self):
        """What has to be the same with the copy."""
        crates = {(self.packages[package]["name"], self.packages[package]["version"]): features
                  for package, features in self.outside.items()}
        return crates, set(self.places(self.files))


def text(value):
    return json.dumps(value, ensure_ascii=False)


def array(values, indent=""):
    line = "[" + ", ".join(text(value) for value in values) + "]"
    if len(line) < 90:
        return line
    return "[\n" + "".join(f"{indent}    {text(value)},\n" for value in values) + f"{indent}]"


def manifest(reading, package):
    """The `Cargo.toml` of one crate with nothing in it that omenhub leaves switched off."""
    about = reading.packages[package]
    features = reading.outside[package]
    node = next(node for node in reading.metadata["resolve"]["nodes"] if node["id"] == package)
    used = {}  # by the name this crate gives to it
    tables = {}
    for edge in node["deps"]:
        if edge["pkg"] not in reading.outside:
            continue
        target = reading.packages[edge["pkg"]]
        for entry in about["dependencies"]:
            if entry["name"] != target["name"] or entry["kind"] == "dev":
                continue
            if entry["target"] and not applies(entry["target"], reading.host, reading.system):
                continue
            name = entry["rename"] or entry["name"]
            on = reading.outside[edge["pkg"]]
            used[name] = on
            way = os.path.relpath(reading.place(edge["pkg"]), reading.place(package))
            parts = [f"path = {text(way)}"]
            if entry["rename"]:
                parts.append(f"package = {text(entry['name'])}")
            if not entry["uses_default_features"]:
                parts.append("default-features = false")
            if asked := [feature for feature in entry["features"] if feature in on]:
                parts.append(f"features = {array(asked)}")
            if entry["optional"]:
                parts.append("optional = true")
            table = "build-dependencies" if entry["kind"] == "build" else "dependencies"
            if entry["target"]:
                table = f"target.'{entry['target']}'.{table}"
            tables.setdefault(table, {})[name] = "{ " + ", ".join(parts) + " }"

    def kept(entry):
        if entry.startswith("dep:"):
            return entry[4:] in used
        if "/" in entry:
            name, feature = entry.split("/")
            return feature in used.get(name.removesuffix("?"), ())
        return entry in features

    lines = ["# Written by tools/bring-rune.py: only what omenhub uses of this crate.", "[package]"]
    lines += [f"{key} = {text(about[key])}" for key in ("name", "version", "edition", "license", "description", "repository")
              if about[key]]
    library = next(target for target in about["targets"] if {"lib", "rlib"} & set(target["kind"]))
    source = Path(library["src_path"]).relative_to(Path(about["manifest_path"]).parent)
    if library["name"].replace("-", "_") != about["name"].replace("-", "_") or str(source) != "src/lib.rs":
        lines += ["", "[lib]", f"name = {text(library['name'])}", f"path = {text(str(source))}"]
    if features:
        lines += ["", "[features]"]
        lines += [f"{name} = {array([entry for entry in about['features'][name] if kept(entry)])}" for name in sorted(features)]
    for table in sorted(tables, key=lambda table: (table.startswith("target"), table)):
        lines += ["", f"[{table}]"] + [f"{name} = {tables[table][name]}" for name in sorted(tables[table])]
    # Parts that were left out leave unused code behind. Rune is checked where it is made.
    lines += ["", "[lints.rust]", 'warnings = "allow"', ""]
    return "\n".join(lines)


def licences(reading):
    """The licence and notice files next to the files that were read, and in the folders above them."""
    rune = reading.folder / "rune"
    tops = {rune, *(home for home in reading.homes() if not home.is_relative_to(rune))}
    folders = set()
    for file in reading.places(reading.files).values():
        for folder in file.parents:
            folders.add(folder)
            if folder in tops:
                break
    return [file for folder in folders for file in folder.iterdir() if file.is_file() and LICENCE.search(file.name)]


def settings(commit):
    """What Cargo has to know about the copy, in the one place where it looks for such things."""
    return f"""# Written by tools/bring-rune.py: the commit that rune/ was copied from. Without it Rune would take
# omenhub's own commit for its own, and be built anew after every one.
[env]
RUNE_BUILD_REV = {text(commit)}
"""


def readme(reading, commit, date):
    third = sorted((about["name"], about["version"], about["license"]) for package in reading.outside
                   for about in [reading.packages[package]] if reading.place(package).parts[0] == "third-party")
    rows = "\n".join(f"| [{name}](https://crates.io/crates/{name}/{version}) | {version} | {licence} |" for name, version, licence in third)
    return f"""# The parts of Rune that omenhub is built from

[Rune]({HOME}) is the toolkit that draws omenhub's window. It is the work of its authors, under the MIT licence:
see [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). This copy is here so that building
omenhub needs nothing from the network.

It was made from commit [`{commit[:12]}`]({HOME}/tree/{commit}) of {date}.

- Every source file is unchanged and lies where it lies in Rune's own repository. Files that the compiler does not
  read for omenhub were left out: other operating systems, switched-off features, Rune's own tests and examples.
- Every `Cargo.toml` was written anew. It names only the crates and features that are in use.
- `third-party/` holds the crates from other authors that Rune uses, cut down in the same way:

| Crate | Version | Licence |
| --- | --- | --- |
{rows}

Please don't change anything here by hand. `tools/bring-rune.py` replaces the whole folder with a newer Rune.
"""


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    checkout = Path(sys.argv[1]).resolve()
    if not (checkout / "crates/rune/Cargo.toml").exists():
        fail(f"{checkout} is not a checkout of Rune")
    commit, date = run("git", "-C", checkout, "log", "-1", "--format=%H %cs").split()
    if run("git", "-C", checkout, "status", "--porcelain", "--untracked-files=no"):
        fail(f"{checkout} has changed files, so commit {commit[:12]} would not say what was copied")
    target = PROJECT / "rune"
    if target.exists() and run("git", "-C", PROJECT, "status", "--porcelain", "--", "rune"):
        fail("rune/ has changes that are not committed, and it would be replaced")

    with tempfile.TemporaryDirectory(prefix="bring-rune.") as temporary:
        temporary = Path(temporary)
        print("Checking omenhub with the whole checkout", flush=True)
        whole = Reading(workspace(temporary / "whole", PROJECT, checkout), {"RUNE_BUILD_REV": commit})
        places = whole.places(whole.files)
        for package in whole.outside:
            for folder in ALSO.get(whole.packages[package]["name"], ()):
                home = Path(whole.packages[package]["manifest_path"]).parent
                places |= whole.places(file for file in (home / folder).rglob("*") if file.is_file())
        # Git keeps no folder without a file in it, and a path cannot go through one that is not there.
        for place, folder in whole.places(whole.crossed).items():
            if not any(file.is_relative_to(place) for file in places):
                places |= whole.places(file for file in folder.iterdir() if file.is_file())
        copy = temporary / "rune"
        for place, file in (places | whole.places(licences(whole))).items():
            (copy / place).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(file, copy / place)
        for package in whole.outside:
            (copy / whole.place(package) / "Cargo.toml").write_text(manifest(whole, package))
        (copy / "README.md").write_text(readme(whole, commit, date))

        print("Checking omenhub with the copy alone", flush=True)
        nothing = temporary / "nothing"
        nothing.mkdir()
        alone = Reading(workspace(temporary / "alone", whole.folder, copy),
                        {"RUNE_BUILD_REV": commit, "CARGO_HOME": str(nothing), "CARGO_NET_OFFLINE": "true"})
        (crates, files), (crates_now, files_now) = whole.summary(), alone.summary()
        for name in sorted(crates.keys() | crates_now.keys()):
            if crates.get(name) != crates_now.get(name):
                fail(f"{name[0]} {name[1]} had the features {crates.get(name)} and has {crates_now.get(name)}")
        if files != files_now:
            fail(f"other files were read: {sorted(str(file) for file in files ^ files_now)[:20]}")

        if target.exists():
            shutil.rmtree(target)
        shutil.copytree(copy, target)
    (PROJECT / ".cargo").mkdir(exist_ok=True)
    (PROJECT / ".cargo/config.toml").write_text(settings(commit))
    run("cargo", "metadata", "--format-version=1", "--offline", cwd=PROJECT)
    copied = [file for file in target.rglob("*") if file.is_file()]
    print(f"rune/ now holds {len(crates)} crates in {len(copied)} files, {sum(file.stat().st_size for file in copied) / 1e6:.0f} MB.")
    kept = run("git", "-C", PROJECT, "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "rune").split("\0")
    if hidden := {str(file.relative_to(PROJECT)) for file in copied} - set(kept):
        fail(f"git would leave out {sorted(hidden)}, see .gitignore")


if __name__ == "__main__":
    main()
