import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { chmod, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { run } from "./npm-package-core.mjs";
import { buildReleaseArchive } from "./release-archive.mjs";

async function sha256(path) {
  const hash = createHash("sha256");
  hash.update(await readFile(path));
  return hash.digest("hex");
}

async function fakePlatformTarball(root, version = "9.9.9") {
  const staged = join(root, "staged");
  await mkdir(join(staged, "package", "bin"), { recursive: true });
  await mkdir(join(staged, "package", "lib", "data", "jieba_dict"), { recursive: true });
  await writeFile(join(staged, "package", "bin", "zg"), "#!/bin/sh\nexit 0\n");
  await chmod(join(staged, "package", "bin", "zg"), 0o755);
  await writeFile(join(staged, "package", "lib", "libzvec_c_api.so"), "sdk");
  await writeFile(join(staged, "package", "lib", "data", "jieba_dict", "jieba.dict.utf8"), "dict");
  await writeFile(join(staged, "package", "package.json"), JSON.stringify({ name: "@zvec/zvec-grep-linux-x64-gnu", version }));
  const tarball = join(root, "platform.tgz");
  run("tar", ["-czf", tarball, "-C", join(staged), "package"], { capture: true });
  return tarball;
}

test("builds a relocatable release archive with install.sh and checksums", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "zg-release-archive-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const tarball = await fakePlatformTarball(root);
  const out = join(root, "out");

  const result = await buildReleaseArchive({ tarball, version: "9.9.9", target: "linux-x64-gnu", out });
  assert.equal(result.archive, join(out, "zg-9.9.9-linux-x64-gnu.tar.gz"));
  assert.equal(result.digest, await sha256(result.archive));

  const members = run("tar", ["-tzf", result.archive], { capture: true }).trim().split("\n").sort();
  assert.deepEqual(members, [
    "zg-9.9.9-linux-x64-gnu/",
    "zg-9.9.9-linux-x64-gnu/bin/",
    "zg-9.9.9-linux-x64-gnu/bin/zg",
    "zg-9.9.9-linux-x64-gnu/install.sh",
    "zg-9.9.9-linux-x64-gnu/lib/",
    "zg-9.9.9-linux-x64-gnu/lib/data/",
    "zg-9.9.9-linux-x64-gnu/lib/data/jieba_dict/",
    "zg-9.9.9-linux-x64-gnu/lib/data/jieba_dict/jieba.dict.utf8",
    "zg-9.9.9-linux-x64-gnu/lib/libzvec_c_api.so",
    "zg-9.9.9-linux-x64-gnu/package.json",
  ]);
  // The installer must travel inside the archive so a downloaded tarball is
  // self-sufficient, and it must stay executable.
  const mode = run("tar", ["-tvzf", result.archive], { capture: true })
    .split("\n").find((line) => line.includes("install.sh"));
  assert.match(mode, /^-rwxr-xr-x/);

  const sums = await readFile(result.sums, "utf8");
  assert.match(sums, new RegExp(`^${result.digest}  zg-9\\.9\\.9-linux-x64-gnu\\.tar\\.gz$`, "m"));

  // A second target appends to the manifest instead of replacing it.
  await buildReleaseArchive({ tarball, version: "9.9.9", target: "linux-arm64-gnu", out });
  const both = (await readFile(result.sums, "utf8")).trim().split("\n");
  assert.equal(both.length, 2);
  assert.ok(both.some((line) => line.endsWith("zg-9.9.9-linux-x64-gnu.tar.gz")));
  assert.ok(both.some((line) => line.endsWith("zg-9.9.9-linux-arm64-gnu.tar.gz")));
});

test("rejects a platform tarball whose version does not match the release", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "zg-release-archive-mismatch-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const tarball = await fakePlatformTarball(root, "9.9.8");
  await assert.rejects(
    buildReleaseArchive({ tarball, version: "9.9.9", target: "linux-x64-gnu", out: join(root, "out") }),
    /packaged version 9\.9\.8 does not match 9\.9\.9/,
  );
});
