import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { execFileSync, execSync } from "node:child_process";
import { join } from "node:path";

/**
 * Version calculation per the AGENTS.md "Versioning (hard rule)".
 *
 * The one checked-in version file is Cargo.toml: [package] version records
 * MAJOR.MINOR plus the starting PATCH of the line, and
 * [package.metadata.version-baseline] records the baseline commit and its
 * starting PATCH. PATCH is calculated, never hand-edited:
 * PATCH(c) = startingPatch + count(c) - count(B), with count(c) the
 * first-parent commit count of c.
 *
 * "Am I on main?" is decided from history, never the branch name: a
 * checkout is on main when HEAD is on the first-parent chain of
 * origin/main; otherwise it is a side branch (or PR merge ref) and the
 * version is the landing version (merge-base count + 1). GitHub Actions
 * checks out detached HEAD, so the branch name cannot decide this.
 */

export interface VersionBaselineInfo {
  /** MAJOR.MINOR line, e.g. "0.1" (derived from Cargo.toml version). */
  majorMinor: string;
  /** Full checked-in Cargo.toml version string, e.g. "0.1.0". */
  packageVersion: string;
  /** Baseline commit SHA where the MAJOR.MINOR line started. */
  baselineCommit: string;
  /** PATCH value of the baseline commit. */
  startingPatch: number;
}

export interface ResolveOptions {
  commit?: string;
  mainRef?: string;
  cwd?: string;
}

const VERSION_RE = /^\d+\.\d+\.\d+$/;

export function isValidVersion(version: string): boolean {
  return VERSION_RE.test(version);
}

export function parseMajorMinor(version: string): string {
  if (!isValidVersion(version)) {
    throw new Error(`Invalid version "${version}": expected MAJOR.MINOR.PATCH`);
  }
  const parts = version.split(".");
  return `${parts[0]}.${parts[1]}`;
}

export function compareVersions(a: string, b: string): number {
  const pa = a.split(".").map(Number);
  const pb = b.split(".").map(Number);
  for (let i = 0; i < 3; i++) {
    if (pa[i] !== pb[i]) return pa[i] - pb[i];
  }
  return 0;
}

export function computePatch(startingPatch: number, countC: number, countB: number): number {
  return startingPatch + countC - countB;
}

export function computeVersion(majorMinor: string, startingPatch: number, countC: number, countB: number): string {
  const patch = computePatch(startingPatch, countC, countB);
  return `${majorMinor}.${patch}`;
}

/** PATCH the side branch will have when it lands: merge-base count + 1. */
export function computeLandingPatch(startingPatch: number, countMergeBase: number, countB: number): number {
  return computePatch(startingPatch, countMergeBase + 1, countB);
}

function git(args: string, cwd?: string): string {
  return execSync(`git ${args}`, { encoding: "utf8", cwd, stdio: ["ignore", "pipe", "pipe"] }).trim();
}

export function firstParentCount(commit: string, cwd?: string): number {
  const out = git(`rev-list --first-parent --count ${commit}`, cwd);
  const n = Number(out);
  if (!Number.isInteger(n) || n < 0) {
    throw new Error(`Unexpected first-parent count for ${commit}: "${out}"`);
  }
  return n;
}

export function mergeBase(a: string, b: string, cwd?: string): string {
  return git(`merge-base ${a} ${b}`, cwd);
}

/**
 * True when the commit sits on the first-parent chain of the default
 * branch (`git rev-list --first-parent <mainRef>`), regardless of the
 * checked-out branch name. GitHub Actions `actions/checkout` always
 * leaves HEAD detached, so the branch name cannot decide this.
 */
export function isCommitOnMainChain(opts: ResolveOptions = {}): boolean {
  const commit = opts.commit ?? "HEAD";
  const mainRef = opts.mainRef ?? resolveMainRef(opts.cwd);
  let commitSha: string;
  try {
    commitSha = git(`rev-parse ${commit}`, opts.cwd);
  } catch {
    return false;
  }
  let chain: string;
  try {
    chain = git(`rev-list --first-parent ${mainRef}`, opts.cwd);
  } catch {
    return false;
  }
  return chain.split("\n").some((line) => line.trim() === commitSha);
}

/** Prefer origin/main, fall back to local main. */
export function resolveMainRef(cwd?: string): string {
  for (const ref of ["origin/main", "main"]) {
    try {
      git(`rev-parse --verify ${ref}`, cwd);
      return ref;
    } catch {
      continue;
    }
  }
  return "main";
}

interface CargoBaseline {
  version?: string;
  "package.metadata"?: Record<string, unknown>;
}

function parseCargoBaseline(cwd: string): CargoBaseline {
  const raw = readFileSync(join(cwd, "Cargo.toml"), "utf8");
  // Bun parses TOML natively; keep a small fallback for other runtimes.
  if (typeof (globalThis as { Bun?: unknown }).Bun === "object") {
    return (globalThis as { Bun: { TOML: { parse: (text: string) => CargoBaseline } } }).Bun.TOML.parse(raw);
  }
  const section = (name: string): string => {
    const re = new RegExp(`\\[${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\]([\\s\\S]*?)(?=\\n\\[|$)`);
    return raw.match(re)?.[1] ?? "";
  };
  const stringField = (body: string, field: string): string | undefined =>
    body.match(new RegExp(`${field}\\s*=\\s*"([^"]*)"`))?.[1];
  const intField = (body: string, field: string): number | undefined => {
    const value = body.match(new RegExp(`${field}\\s*=\\s*(\\d+)`))?.[1];
    return value === undefined ? undefined : Number(value);
  };
  const baselineBody = section("package.metadata.version-baseline");
  return {
    version: stringField(section("package"), "version"),
    "package.metadata": {
      "version-baseline": {
        commit: stringField(baselineBody, "commit"),
        "starting-patch": intField(baselineBody, "starting-patch"),
      },
    },
  };
}

export function readBaseline(cwd?: string): VersionBaselineInfo {
  const root = cwd ?? process.cwd();
  const parsed = parseCargoBaseline(root) as {
    package?: { version?: string; metadata?: Record<string, unknown> };
    version?: string;
  };
  const pkgVersion = parsed.package?.version ?? parsed.version;
  if (typeof pkgVersion !== "string" || !isValidVersion(pkgVersion)) {
    throw new Error(`Cargo.toml version must be MAJOR.MINOR.PATCH, got "${String(pkgVersion)}"`);
  }
  const metadata = (parsed.package?.metadata ?? parsed["package.metadata"] ?? {}) as Record<string, unknown>;
  const baseline = metadata["version-baseline"] as
    | { commit?: unknown; "starting-patch"?: unknown; startingPatch?: unknown }
    | undefined;
  if (!baseline || typeof baseline.commit !== "string" || (typeof baseline["starting-patch"] !== "number" && typeof baseline.startingPatch !== "number")) {
    throw new Error("Cargo.toml is missing [package.metadata.version-baseline] { commit, starting-patch }");
  }
  const startingPatch = (baseline["starting-patch"] ?? baseline.startingPatch) as number;
  if (!Number.isInteger(startingPatch) || startingPatch < 0) {
    throw new Error(`version-baseline starting-patch must be a non-negative integer, got "${String(startingPatch)}"`);
  }
  return {
    majorMinor: parseMajorMinor(pkgVersion),
    packageVersion: pkgVersion,
    baselineCommit: baseline.commit,
    startingPatch,
  };
}

/** Version of the given commit itself (correct when on main). */
export function resolveHeadVersion(opts: ResolveOptions = {}): string {
  const info = readBaseline(opts.cwd);
  const countB = firstParentCount(info.baselineCommit, opts.cwd);
  const countC = firstParentCount(opts.commit ?? "HEAD", opts.cwd);
  return computeVersion(info.majorMinor, info.startingPatch, countC, countB);
}

/** Version the current HEAD will have once merged onto main. */
export function resolveLandingVersion(opts: ResolveOptions = {}): string {
  const info = readBaseline(opts.cwd);
  const countB = firstParentCount(info.baselineCommit, opts.cwd);
  const mainRef = opts.mainRef ?? resolveMainRef(opts.cwd);
  const base = mergeBase(opts.commit ?? "HEAD", mainRef, opts.cwd);
  const countBase = firstParentCount(base, opts.cwd);
  const patch = computeLandingPatch(info.startingPatch, countBase, countB);
  return `${info.majorMinor}.${patch}`;
}

/**
 * App version for the current checkout: HEAD's version when HEAD is on
 * the default branch's first-parent chain, otherwise the landing
 * version (merge-base + 1) for a side branch (see rule point 2).
 * Branch names are not used: checkout is detached in CI.
 */
export function resolveVersion(opts: ResolveOptions = {}): string {
  const mainRef = opts.mainRef ?? resolveMainRef(opts.cwd);
  const commit = opts.commit ?? "HEAD";
  if (commit !== "HEAD") {
    return resolveHeadVersion({ ...opts, mainRef, commit });
  }
  if (isCommitOnMainChain({ commit, mainRef, cwd: opts.cwd })) {
    return resolveHeadVersion({ ...opts, mainRef, commit });
  }
  return resolveLandingVersion({ ...opts, mainRef, commit });
}

/** Alias used by the build. */
export function getAppVersion(cwd?: string): string {
  return resolveVersion({ cwd });
}

const VERSION_LITERAL_RE = /(?<![\d.])(\d+\.\d+\.\d+)(?![\d.])/;

export function findHardcodedVersionStrings(cwd?: string): string[] {
  const hits: string[] = [];
  const root = join(cwd ?? process.cwd(), "src");
  if (existsSync(root)) {
    const files: string[] = [];
    const walk = (dir: string): void => {
      for (const entry of readdirSync(dir)) {
        const full = join(dir, entry);
        const st = statSync(full);
        if (st.isDirectory()) walk(full);
        else if (full.endsWith(".rs")) files.push(full);
      }
    };
    walk(root);
    for (const file of files) {
      // Inline unit tests (after #[cfg(test)]) may keep fixture versions.
      const text = readFileSync(file, "utf8").split("#[cfg(test)]")[0] ?? "";
      if (VERSION_LITERAL_RE.test(text)) hits.push(file);
    }
  }
  const skill = join(cwd ?? process.cwd(), "skills", "winks", "SKILL.md");
  if (existsSync(skill)) {
    const text = readFileSync(skill, "utf8");
    if (!text.includes("{{VERSION}}") || VERSION_LITERAL_RE.test(text)) hits.push(skill);
  }
  return hits;
}

export function builtBinaryVersion(cwd?: string): string | null {
  const root = cwd ?? process.cwd();
  const binary = join(root, "target", "debug", "winks");
  if (!existsSync(binary)) {
    try {
      execSync("cargo build --quiet", { cwd: root, stdio: ["ignore", "pipe", "pipe"] });
    } catch {
      return null;
    }
  }
  if (!existsSync(binary)) return null;
  let output: string;
  try {
    output = execFileSync(binary, ["--version"], { encoding: "utf8" });
  } catch {
    return null;
  }
  const token = output.trim().split(/\s+/)[1];
  return token === undefined ? null : token;
}

export function listReleaseTags(cwd?: string): string[] {
  try {
    const out = git("tag --list 'v*.*.*'", cwd);
    return out
      .split("\n")
      .map((line) => line.trim())
      .filter((line) => line.startsWith("v") && isValidVersion(line.slice(1)))
      .map((line) => line.slice(1));
  } catch {
    return [];
  }
}

export function checkIntentionalBump(input: {
  baseRef: string;
  labels: string[];
  body: string;
  cwd?: string;
}): { changed: boolean; declared: boolean } {
  const cwd = input.cwd;
  const show = (ref: string): { version?: string; versionBaseline?: { commit?: string; startingPatch?: number } } => {
    const out = execSync(`git show ${ref}:Cargo.toml`, {
      encoding: "utf8",
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
    });
    // Parse the three baseline fields without a TOML dependency.
    const section = (name: string): string => {
      const re = new RegExp(`\\[${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\]([\\s\\S]*?)(?=\\n\\[|$)`);
      return out.match(re)?.[1] ?? "";
    };
    const stringField = (body: string, field: string) => body.match(new RegExp(`${field}\\s*=\\s*"([^"]*)"`))?.[1];
    const intField = (body: string, field: string) => {
      const value = body.match(new RegExp(`${field}\\s*=\\s*(\\d+)`))?.[1];
      return value === undefined ? undefined : Number(value);
    };
    const baselineBody = section("package.metadata.version-baseline");
    const commit = stringField(baselineBody, "commit");
    const startingPatch = intField(baselineBody, "starting-patch");
    return {
      version: stringField(section("package"), "version"),
      versionBaseline: commit !== undefined && startingPatch !== undefined ? { commit, startingPatch } : undefined,
    };
  };
  let basePkg: { version?: string; versionBaseline?: { commit?: string; startingPatch?: number } };
  try {
    basePkg = show(input.baseRef);
  } catch {
    return { changed: false, declared: true };
  }
  const headPkg = (() => {
    const info = readBaseline(cwd);
    return { version: info.packageVersion, versionBaseline: { commit: info.baselineCommit, startingPatch: info.startingPatch } };
  })();
  const baseMajorMinor = typeof basePkg.version === "string" ? parseMajorMinor(basePkg.version) : null;
  const headMajorMinor = typeof headPkg.version === "string" ? parseMajorMinor(headPkg.version) : null;
  const baseBaseline = basePkg.versionBaseline?.commit ?? null;
  const headBaseline = headPkg.versionBaseline?.commit ?? null;
  const basePatch = basePkg.versionBaseline?.startingPatch ?? null;
  const headPatch = headPkg.versionBaseline?.startingPatch ?? null;
  // Establishing the first baseline (base had none) is setup, not a bump.
  const hadBaseline = basePkg.versionBaseline !== undefined;
  const baselineChanged = hadBaseline && (baseBaseline !== headBaseline || basePatch !== headPatch);
  const changed = baseMajorMinor !== headMajorMinor || baselineChanged;
  if (!changed) return { changed: false, declared: true };
  const hasLabel = input.labels.some((label) => label.toLowerCase() === "version-bump");
  const bodyDeclares = /version-bump/i.test(input.body);
  return { changed: true, declared: hasLabel || bodyDeclares };
}

function main(): void {
  const args = process.argv.slice(2);
  const cmd = args.find((a) => !a.startsWith("-"));
  const hasCheck = args.includes("--check");
  if (cmd === undefined && args.includes("--print")) {
    console.log(resolveVersion());
    return;
  }
  if (hasCheck) {
    const version = resolveVersion();
    if (!isValidVersion(version)) {
      console.error(`Computed version "${version}" is not MAJOR.MINOR.PATCH`);
      process.exit(1);
    }
    const info = readBaseline();
    if (!version.startsWith(`${info.majorMinor}.`)) {
      console.error(`Computed version "${version}" does not start with MAJOR.MINOR "${info.majorMinor}" from Cargo.toml`);
      process.exit(1);
    }
    if (!isValidVersion(info.packageVersion)) {
      console.error(`Checked-in version "${info.packageVersion}" is not MAJOR.MINOR.PATCH`);
      process.exit(1);
    }
    if (info.packageVersion !== `${info.majorMinor}.${info.startingPatch}`) {
      console.error(
        `Checked-in Cargo.toml version "${info.packageVersion}" is not the baseline version "${info.majorMinor}.${info.startingPatch}"`,
      );
      process.exit(1);
    }
    const tags = listReleaseTags();
    const highest = tags.reduce<string | null>((best, tag) => (best === null || compareVersions(tag, best) > 0 ? tag : best), null);
    if (highest !== null && compareVersions(version, highest) < 0) {
      console.error(`Computed version "${version}" goes backwards below released tag v${highest}`);
      process.exit(1);
    }
    const hardcoded = findHardcodedVersionStrings();
    if (hardcoded.length > 0) {
      console.error(`Hardcoded version strings found (use the computed version): ${hardcoded.join(", ")}`);
      process.exit(1);
    }
    if (args.includes("--check-built")) {
      const built = builtBinaryVersion();
      if (built === null) {
        console.error("No built binary (target/debug/winks) found for --check-built");
        process.exit(1);
      }
      if (built !== version) {
        console.error(`Built binary reports "${built}", computed version is "${version}"`);
        process.exit(1);
      }
    }
    const eventName = process.env["GITHUB_EVENT_NAME"] ?? "";
    const baseRefFlag = args.find((a) => a.startsWith("--base-ref="));
    const baseRef = baseRefFlag ? baseRefFlag.slice("--base-ref=".length) : (process.env["BASE_REF"] ?? "origin/main");
    const isPR = eventName === "pull_request" || baseRefFlag !== undefined;
    if (isPR) {
      let labels: unknown = [];
      try {
        labels = JSON.parse(process.env["PR_LABELS"] ?? "[]") as unknown;
      } catch {
        labels = [];
      }
      const body = process.env["PR_BODY"] ?? "";
      const result = checkIntentionalBump({
        baseRef,
        labels: Array.isArray(labels) ? (labels as string[]) : [],
        body,
      });
      if (result.changed && !result.declared) {
        console.error(
          `MAJOR.MINOR or baseline changed vs ${baseRef} without a deliberate bump (add the "version-bump" label or mention version-bump in the PR body)`,
        );
        process.exit(1);
      }
    }
    console.log(version);
    return;
  }
  // Default: print the app version.
  console.log(resolveVersion());
}

const invokedAsScript = process.argv[1] !== undefined && process.argv[1].endsWith("version.ts");
if (invokedAsScript) {
  try {
    main();
  } catch (error) {
    console.error(`version: ${error instanceof Error ? error.message : String(error)}`);
    process.exit(1);
  }
}
