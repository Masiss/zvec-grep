#!/usr/bin/env node
// Build a self-contained release archive from a packaged platform tarball.
//
// The npm platform tarball already carries the relocatable payload (bin/zg plus
// lib/ with the RUNPATH $ORIGIN:$ORIGIN/../lib). This script reshapes it into
// the layout install.sh expects and writes a checksum manifest, so releases do
// not need npm at all.
//
//   node scripts/release-archive.mjs \
//     --tarball dist/npm/release/tarballs/zvec-zvec-grep-linux-x64-gnu-0.4.0-rc.4.tgz \
//     --version 0.4.0-rc.4 --target linux-x64-gnu --out dist/release
import { access, chmod, copyFile, mkdir, mkdtemp, readFile, rename, rm, writeFile } from "node:fs/promises";
import { constants } from "node:fs";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { run, workspaceDir } from "./npm-package-core.mjs";

const INSTALLER = resolve(workspaceDir, "..", "install.sh");
const ARCHIVE_NAME = (version, target) => `zg-${version}-${target}.tar.gz`;

function parseArguments(argv) {
  const options = { tarball: undefined, version: undefined, target: undefined, out: "dist/release" };
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    const value = argv[index + 1];
    switch (flag) {
      case "--tarball": options.tarball = value; index += 1; break;
      case "--version": options.version = value; index += 1; break;
      case "--target": options.target = value; index += 1; break;
      case "--out": options.out = value; index += 1; break;
      case "--help":
        console.log("usage: release-archive.mjs --tarball FILE --version V --target T [--out DIR]");
        process.exit(0);
        break;
      default:
        throw new Error(`unknown argument: ${flag}`);
    }
  }
  for (const [name, value] of Object.entries(options)) {
    if (name !== "out" && !value) throw new Error(`missing required option: --${name}`);
  }
  return options;
}

async function sha256File(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}

export async function buildReleaseArchive({ tarball, version, target, out }) {
  const outDir = resolve(out);
  await mkdir(outDir, { recursive: true });
  const work = await mkdtemp(join(tmpdir(), "zg-release-"));
  try {
    run("tar", ["-xzf", resolve(tarball), "-C", work], { capture: true });
    const packed = join(work, "package");
    const staged = join(work, `zg-${version}-${target}`);
    await rename(packed, staged);
    const binary = join(staged, "bin", "zg");
    await access(binary, constants.X_OK);
    await copyFile(INSTALLER, join(staged, "install.sh"));
    await chmod(join(staged, "install.sh"), 0o755);
    const payload = JSON.parse(await readFile(join(staged, "package.json"), "utf8"));
    if (payload.version !== version) {
      throw new Error(`packaged version ${payload.version} does not match ${version}`);
    }
    const archive = join(outDir, ARCHIVE_NAME(version, target));
    await rm(archive, { force: true });
    // Deterministic-ish archive: stable member order and no host ownership.
    await run("tar", [
      "--sort=name", "--owner=0", "--group=0", "--numeric-owner",
      "-czf", archive, "-C", work, basename(staged),
    ], { capture: true });
    const digest = await sha256File(archive);
    const sums = join(outDir, "SHA256SUMS");
    let previous = "";
    try { previous = await readFile(sums, "utf8"); } catch { /* first target */ }
    const lines = previous.split("\n").filter((line) => line && !line.endsWith(`  ${basename(archive)}`));
    lines.push(`${digest}  ${basename(archive)}`);
    await writeFile(sums, `${lines.sort().join("\n")}\n`);
    return { archive, digest, sums };
  } finally {
    await rm(work, { recursive: true, force: true });
  }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const options = parseArguments(process.argv.slice(2));
  const result = await buildReleaseArchive(options);
  console.log(`archive: ${result.archive}`);
  console.log(`sha256:  ${result.digest}`);
  console.log(`sums:    ${result.sums}`);
}
