import { describe, expect, it } from "bun:test";
import { execSync } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  checkIntentionalBump,
  compareVersions,
  computeLandingPatch,
  computePatch,
  computeVersion,
  findHardcodedVersionStrings,
  firstParentCount,
  isCommitOnMainChain,
  isValidVersion,
  listReleaseTags,
  parseMajorMinor,
  readBaseline,
  resolveHeadVersion,
  resolveLandingVersion,
  resolveVersion,
} from "./version";

describe("version format", () => {
  it("accepts only MAJOR.MINOR.PATCH", () => {
    expect(isValidVersion("0.1.16")).toBe(true);
    expect(isValidVersion("1.0.0")).toBe(true);
    expect(isValidVersion("0.1")).toBe(false);
    expect(isValidVersion("1.0")).toBe(false);
    expect(isValidVersion("v0.1.16")).toBe(false);
    expect(isValidVersion("0.1.16-foo")).toBe(false);
  });

  it("extracts MAJOR.MINOR for the checked-in line", () => {
    expect(parseMajorMinor("0.1.0")).toBe("0.1");
    expect(parseMajorMinor("1.2.62")).toBe("1.2");
  });

  it("rejects a version without PATCH", () => {
    expect(() => parseMajorMinor("1.0")).toThrow();
  });

  it("compares versions as numbers", () => {
    expect(compareVersions("0.1.17", "0.1.0")).toBeGreaterThan(0);
    expect(compareVersions("0.1.0", "0.1.0")).toBe(0);
    expect(compareVersions("0.2.0", "0.1.99")).toBeGreaterThan(0);
  });
});

describe("version calculation", () => {
  it("gives the root commit the starting PATCH", () => {
    // count(root) == count(B), so PATCH == starting PATCH.
    expect(computePatch(1, 1, 1)).toBe(1);
    expect(computeVersion("0.2", 1, 1, 1)).toBe("0.2.1");
  });

  it("climbs one PATCH per first-parent commit on main", () => {
    expect(computePatch(1, 14, 1)).toBe(14);
    expect(computeVersion("0.2", 1, 14, 1)).toBe("0.2.14");
    expect(computeVersion("0.2", 1, 15, 1)).toBe("0.2.15");
  });

  it("never resets PATCH within the same MAJOR.MINOR line", () => {
    expect(computePatch(1, 2, 1)).toBe(2);
    expect(computePatch(1, 100, 1)).toBe(100);
  });

  it("landing version is merge-base count plus one", () => {
    // Side-branch commits do not count until they land: even a branch
    // with several commits only advances PATCH by one on arrival.
    // Here the merge-base is the main tip (14), so landing is 15.
    expect(computeLandingPatch(1, 14, 1)).toBe(15);
    expect(computeLandingPatch(1, 1, 1)).toBe(2);
  });

  it("respects a non-0 starting PATCH after a deliberate bump", () => {
    // New baseline at count 14 with starting PATCH 0: that commit is 1.0.0.
    expect(computeVersion("1.0", 0, 14, 14)).toBe("1.0.0");
    expect(computeVersion("1.0", 0, 15, 14)).toBe("1.0.1");
  });

  it("respects the v0.1.0 tag baseline of this repo", () => {
    // B is the v0.1.0 commit (count 6, starting PATCH 0); count 22 is 0.1.16.
    expect(computeVersion("0.1", 0, 6, 6)).toBe("0.1.0");
    expect(computeVersion("0.1", 0, 22, 6)).toBe("0.1.16");
    expect(computeVersion("0.1", 0, 23, 6)).toBe("0.1.17");
  });
});

describe("version calculation in this repo", () => {
  it("reads the checked-in baseline from Cargo.toml", () => {
    const info = readBaseline();
    expect(info.majorMinor).toBe("0.1");
    expect(info.packageVersion).toBe("0.1.0");
    expect(info.startingPatch).toBe(0);
    expect(info.baselineCommit).toMatch(/^[0-9a-f]{40}$/);
    expect(info.packageVersion).toBe(`${info.majorMinor}.${info.startingPatch}`);
  });

  it("gives the baseline commit its checked-in version", () => {
    const info = readBaseline();
    expect(resolveHeadVersion({ commit: info.baselineCommit })).toBe(info.packageVersion);
  });

  it("gives HEAD its first-parent version on main", () => {
    const info = readBaseline();
    const countB = firstParentCount(info.baselineCommit);
    const countHead = firstParentCount("HEAD");
    const head = resolveHeadVersion();
    const landing = resolveLandingVersion();
    expect(isValidVersion(head)).toBe(true);
    expect(isValidVersion(landing)).toBe(true);
    expect(head).toBe(computeVersion(info.majorMinor, info.startingPatch, countHead, countB));
    expect(head.startsWith("0.1.")).toBe(true);
    expect(landing.startsWith("0.1.")).toBe(true);
  });

  it("gives the side branch the landing version (merge-base plus one)", () => {
    const info = readBaseline();
    const countB = firstParentCount(info.baselineCommit);
    const base = execSync("git merge-base HEAD origin/main", {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
    const countBase = firstParentCount(base);
    expect(resolveLandingVersion()).toBe(computeVersion(info.majorMinor, info.startingPatch, countBase + 1, countB));
  });

  it("resolves the app version through the same path the build uses", () => {
    const version = resolveVersion();
    expect(isValidVersion(version)).toBe(true);
    expect(version.startsWith("0.1.")).toBe(true);
  });

  it("never goes below a released tag", () => {
    const version = resolveVersion();
    const tags = listReleaseTags();
    for (const tag of tags) {
      expect(compareVersions(version, tag)).toBeGreaterThanOrEqual(0);
    }
  });
});

function git(cwd: string, args: string): string {
  return execSync(`git ${args}`, { encoding: "utf8", cwd, stdio: ["ignore", "pipe", "pipe"] }).trim();
}

function commit(cwd: string, name: string, msg: string): void {
  writeFileSync(join(cwd, name), msg);
  git(cwd, "add .");
  git(cwd, `commit -m "${msg}"`);
}

function cargoToml(root: string, version: string, startingPatch: number): string {
  return [
    "[package]",
    'name = "scratch"',
    `version = "${version}"`,
    "",
    "[package.metadata.version-baseline]",
    `commit = "${root}"`,
    `starting-patch = ${startingPatch}`,
    "",
  ].join("\n");
}

// Main holds root + Cargo.toml (count 2). Baseline is the root commit.
function setupVersionedRepo(dir: string): string {
  git(dir, "init -b main");
  git(dir, "config user.email test@example.com");
  git(dir, "config user.name Test");
  commit(dir, "a.txt", "root");
  const root = git(dir, "rev-parse HEAD");
  writeFileSync(join(dir, "Cargo.toml"), cargoToml(root, "0.2.0", 1));
  git(dir, "add Cargo.toml");
  git(dir, 'commit -m "cargo"');
  return root;
}

describe("detached HEAD version", () => {
  it("uses HEAD's version for a detached checkout at the tip of main", () => {
    const dir = mkdtempSync(join(tmpdir(), "winks-version-"));
    try {
      setupVersionedRepo(dir);
      const tip = git(dir, "rev-parse HEAD");
      git(dir, `checkout --detach ${tip}`);
      expect(isCommitOnMainChain({ cwd: dir })).toBe(true);
      expect(resolveVersion({ cwd: dir })).toBe("0.2.2");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("uses the landing version for a detached side-branch commit", () => {
    const dir = mkdtempSync(join(tmpdir(), "winks-version-"));
    try {
      setupVersionedRepo(dir);
      git(dir, "checkout -b feature");
      commit(dir, "b.txt", "one");
      commit(dir, "c.txt", "two");
      const featureTip = git(dir, "rev-parse HEAD");
      git(dir, `checkout --detach ${featureTip}`);
      expect(isCommitOnMainChain({ cwd: dir })).toBe(false);
      // Two side commits, but landing advances PATCH by one only.
      expect(resolveVersion({ cwd: dir })).toBe("0.2.3");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("uses the landing version for a detached PR merge ref", () => {
    const dir = mkdtempSync(join(tmpdir(), "winks-version-"));
    try {
      setupVersionedRepo(dir);
      git(dir, "checkout -b feature");
      commit(dir, "b.txt", "one");
      const featureTip = git(dir, "rev-parse HEAD");
      git(dir, "checkout main");
      // Merge commit with main as first parent, without moving main yet.
      const tree = git(dir, "rev-parse HEAD^{tree}");
      const merge = git(dir, `commit-tree ${tree} -p HEAD -p ${featureTip} -m merge`);
      git(dir, `checkout --detach ${merge}`);
      expect(isCommitOnMainChain({ cwd: dir })).toBe(false);
      expect(resolveVersion({ cwd: dir })).toBe("0.2.3");
      // Once main points at the merge commit, the same commit reports the
      // same version as its own first-parent version.
      git(dir, `update-ref refs/heads/main ${merge}`);
      expect(isCommitOnMainChain({ cwd: dir })).toBe(true);
      expect(resolveVersion({ cwd: dir })).toBe("0.2.3");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("counts a merge commit as one first-parent step", () => {
    const dir = mkdtempSync(join(tmpdir(), "winks-version-"));
    try {
      setupVersionedRepo(dir);
      git(dir, "checkout -b feature");
      commit(dir, "b.txt", "one");
      commit(dir, "c.txt", "two");
      git(dir, "checkout main");
      git(dir, "merge --no-ff feature -m merge");
      expect(resolveVersion({ cwd: dir })).toBe("0.2.3");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("gives the root commit MAJOR.MINOR.1", () => {
    const dir = mkdtempSync(join(tmpdir(), "winks-version-"));
    try {
      const root = setupVersionedRepo(dir);
      expect(resolveHeadVersion({ commit: root, cwd: dir })).toBe("0.2.1");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe("hardcoded version scan", () => {
  it("flags a literal version in src but not IPs or test fixtures", () => {
    const dir = mkdtempSync(join(tmpdir(), "winks-version-"));
    try {
      mkdirSync(join(dir, "src"), { recursive: true });
      writeFileSync(join(dir, "src", "main.rs"), 'fn main() { println!("0.2.3"); }\n');
      writeFileSync(join(dir, "src", "ip.rs"), 'const URL: &str = "http://127.0.0.1:9/x";\n');
      writeFileSync(
        join(dir, "src", "tests.rs"),
        '#[cfg(test)]\nmod t { #[test] fn t() { assert_eq!("x", "0.2.3"); } }\n',
      );
      const hits = findHardcodedVersionStrings(dir);
      expect(hits.map((hit) => hit.split("/").pop())).toEqual(["main.rs"]);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe("intentional bump declaration", () => {
  it("needs a declaration when MAJOR.MINOR changes", () => {
    const dir = mkdtempSync(join(tmpdir(), "winks-version-"));
    try {
      setupVersionedRepo(dir);
      writeFileSync(join(dir, "Cargo.toml"), cargoToml(git(dir, "rev-list --max-parents=0 HEAD"), "0.3.0", 0));
      expect(checkIntentionalBump({ baseRef: "main", labels: [], body: "", cwd: dir }).declared).toBe(false);
      expect(checkIntentionalBump({ baseRef: "main", labels: ["version-bump"], body: "", cwd: dir }).declared).toBe(true);
      expect(checkIntentionalBump({ baseRef: "main", labels: [], body: "version-bump", cwd: dir }).declared).toBe(true);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("does not require a declaration when nothing changed", () => {
    const dir = mkdtempSync(join(tmpdir(), "winks-version-"));
    try {
      setupVersionedRepo(dir);
      expect(checkIntentionalBump({ baseRef: "main", labels: [], body: "", cwd: dir })).toEqual({
        changed: false,
        declared: true,
      });
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
