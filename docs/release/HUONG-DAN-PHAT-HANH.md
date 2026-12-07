# Hướng dẫn phát hành `zg` (bản Rust) — không dùng npm

Tài liệu này là quy trình chuẩn để phát hành CLI `zg` dưới dạng **release asset trên
GitHub** (tarball + `SHA256SUMS` + `install.sh`). Người dùng cài bằng một dòng `curl`,
không cần npm, không cần Node.js.

Viết ngày 2026-12-07, dựa trên lần phát hành `0.4.0-rc.4`. Bằng chứng của lần đó:
`docs/rag/receipts/rc4-qualification-20261207/FINAL-REPORT.md`.

## 1. Phạm vi hiện tại

| Hạng mục | Giá trị |
|---|---|
| Nền tảng | `linux-x64-gnu` (x86_64 Linux) |
| Variant | `cpu` (không kèm component CUDA) |
| Sàn glibc của host | **2.39** (Ubuntu 24.04 trở lên) |
| Cổng cài | `install.sh` + release asset |
| Cổng **không** dùng | npm registry, `@zvec/*` (không còn là kênh phát hành) |

Ngoài phạm vi (chưa từng được qualify): `darwin-arm64`, `darwin-x64`, `linux-arm64-gnu`,
`win32-x64-msvc`, `win32-arm64-msvc`, và mọi biến thể CUDA.

## 2. Các thành phần tham gia

| File | Vai trò |
|---|---|
| `rust/Cargo.toml` | Nguồn của `version` (`0.4.0-rc.4`, …). Tag = `v` + version này |
| `.github/workflows/native.yml` | Build SDK zvec (Arrow/Boost) trong `ubuntu:20.04` → glibc 2.31, upload artifact `native-sdk-linux` |
| `.github/workflows/rust-package-build.yml` | Build binary trong container glibc 2.39, đóng gói payload, upload artifact `rust-native-linux-x64-gnu` |
| `.github/workflows/rust-publish.yml` | Dry-run kiểm định: build + collect + cài thử + chạy smoke/e2e. **Không** dùng để phát hành nữa |
| `.github/workflows/release.yml` | Phát hành thật: build → tạo archive → cài thử từ `file://` → tạo tag + GitHub Release + upload asset |
| `rust/scripts/release-archive.mjs` | Biến payload platform thành `zg-<version>-<target>.tar.gz`, sinh `SHA256SUMS` |
| `install.sh` (repo root) | Trình cài cho người dùng; cũng được nhúng vào trong tarball |
| `rust/npm/platforms.json` | Khai báo target, tên package, `minGlibc` (được `check-glibc.py` kiểm) |

## 3. Điều kiện trước khi bắt đầu

1. **Worktree sạch.** `git status --short` phải rỗng.
   Lý do: `build.rs` ghi `git.commit`/`git.dirty` vào `--build-info`, và bước smoke
   **từ chối** payload nếu `dirty != false` hoặc commit không phải 40 ký tự hex.
2. **Version đúng** trong `rust/Cargo.toml`; tag sẽ là `v<version>`.
3. **Commit đã push lên `main`.** Workflow `release.yml` chạy từ `main`; tag được tạo
   tại đúng SHA của `main` lúc dispatch.
4. Máy có `gh` đã đăng nhập, `docker` đang chạy (nếu muốn kiểm tra local).

```sh
git status --short            # phải rỗng
grep -m1 '^version' rust/Cargo.toml
git rev-parse --short HEAD
```

## 4. Quy trình 5 bước

### Bước 1 — Kiểm tra local (nhanh, không tốn CI)

```sh
cd rust
node --test scripts/npm-local.test.mjs scripts/release-archive.test.mjs npm/meta/install.test.cjs
```

Kỳ vọng: `fail 0`. Bộ test này khoá hành vi đóng gói: payload có `lib/data/jieba_dict`,
archive có `install.sh`, checksum đúng, archive sai version thì báo lỗi.

### Bước 2 — Dry-run trên CI (bắt buộc phải xanh)

```sh
cd /path/to/zvec-grep
gh workflow run rust-publish.yml -R Masiss/zvec-grep --ref main \
  -f publish=false -f cuda=false -f platform=linux-x64-gnu -f variant=cpu -f dist_tag=rust-canary
```

Theo dõi: `gh run watch <run-id> -R Masiss/zvec-grep --exit-status`.

Phải xanh **cả 5 job**:

| Job | Nội dung |
|---|---|
| `Validate release source` | manifest + version + release ref |
| `native SDK` | tái dùng SDK đã cache (khoảng 50 giây khi hit) |
| `Build linux-x64-gnu` | build trong container glibc 2.39, đóng gói payload |
| `Collect selected downloadable packages` | gom package + `release.json` |
| `Verify installed artifacts on CPU` | cài thử, `artifact-smoke --expect-cpu`, `e2e --cpu-package` |

Job `Verify … on GPU`, `Publish …`, `Promote …` phải **skipped** (đúng với `publish=false`).

### Bước 3 — Merge vào `main`

```sh
git fetch origin main
git rev-list --left-right --count origin/main...HEAD   # kỳ vọng: 0   <n>
git push origin HEAD:main
```

Nếu `origin/main` là ancestor của nhánh phát hành thì đây là fast-forward, không tạo
merge commit. Nếu **không** phải ancestor (main đã có commit mới), phải merge/rebase
tay rồi chạy lại Bước 2 trước khi phát hành.

### Bước 4 — Phát hành

```sh
gh workflow run release.yml -R Masiss/zvec-grep --ref main \
  -f tag=v0.4.0-rc.4 -f draft=false
```

- Version có hậu tố (`-rc`, `-beta`, …) → workflow tự thêm `--prerelease`.
- `draft=true` chỉ nên dùng khi muốn xem asset trước; **draft không tải được** bằng
  `install.sh` (asset của draft cần xác thực).
- Workflow này tạo tag tại `$GITHUB_SHA` của `main` và upload 3 asset:
  `zg-<version>-linux-x64-gnu.tar.gz`, `SHA256SUMS`, `install.sh`.

Bên trong job `release` có một bước **cài thử từ `file://`** rồi chạy `zg --version` và
`zg --rg`; bước này fail thì không có gì được upload.

### Bước 5 — Kiểm chứng sau phát hành

```sh
gh release view v0.4.0-rc.4 -R Masiss/zvec-grep --json assets --jq '.assets[].name'
```

Kỳ vọng đúng 3 asset ở trên. Sau đó kiểm tra bằng chính đường người dùng:

```sh
curl -fsSL https://raw.githubusercontent.com/Masiss/zvec-grep/main/install.sh | sh
zg --version                       # phải in đúng version vừa phát hành
mkdir -p /tmp/ws && printf 'NEEDLE\n' > /tmp/ws/a.txt
(cd /tmp/ws && zg --rg NEEDLE --color never)
```

Nếu cần ghim version (CI, máy khác):

```sh
curl -fsSL https://raw.githubusercontent.com/Masiss/zvec-grep/main/install.sh \
  | sh -s -- --version 0.4.0-rc.4
```

## 5. `install.sh` làm gì

1. Dò nền tảng: chỉ nhận Linux x86_64 → `linux-x64-gnu`.
2. Kiểm tra `getconf GNU_LIBC_VERSION` ≥ 2.39, báo lỗi rõ nếu thấp hơn.
3. Xác định version: `--version`/`ZG_VERSION`, nếu không có thì gọi GitHub API
   (`/releases/latest`, fallback sang danh sách release vì repo chỉ có prerelease).
4. Tải `<base>/<tag>/zg-<version>-<target>.tar.gz` và `SHA256SUMS`, verify SHA-256.
   Mặc định chỉ cho `https`; `http`/`file` chỉ mở khi tự đặt `ZG_INSTALL_BASE_URL`.
5. Giải nén vào `$PREFIX/lib/zvec-grep/<version>/`, symlink `$PREFIX/bin/zg`.
6. Tự chạy `zg --version` để chắc binary chạy được.

Mặc định `PREFIX`: root → `/usr/local`, user → `$HOME/.local`.

Payload tự tìm thư viện nhờ `RUNPATH` của binary: `$ORIGIN:$ORIGIN/../lib`, nên **không**
cần `LD_LIBRARY_PATH`. Vì vậy giữ nguyên cấu trúc `bin/` + `lib/` khi đóng gói.

Cấu trúc bên trong tarball:

```
zg-<version>-linux-x64-gnu/
  bin/zg
  lib/libzvec_c_api.so
  lib/libonnxruntime.so.1
  lib/data/jieba_dict/{jieba.dict.utf8,hmm_model.utf8}
  install.sh
  package.json, LICENSE, checksums.json
```

## 6. Sự cố đã gặp và cách xử lý

| Dấu hiệu | Nguyên nhân | Cách sửa |
|---|---|---|
| `Artifact not found for name: native-sdk-linux` | Build job tải SDK từ chính run hiện tại, nhưng workflow không gọi `native.yml` | `release.yml` phải có job `native` (`uses: ./.github/workflows/native.yml`) và `build: needs: native` |
| `installed build provenance is incomplete or does not match the payload` | (a) worktree dirty; (b) container build thiếu git metadata | (a) commit hết trước khi build; (b) truyền `GIT_CONFIG_COUNT/KEY_0/VALUE_0` với `safe.directory=/work` vào container build |
| `git.commit = "unknown", dirty = true` trong `--build-info` | git từ chối repo do "dubious ownership" khi chạy root trên mount read-only | như trên: `safe.directory=/work` (đã có trong `rust-package-build.yml`) |
| smoke báo lỗi zvec version | assertion hardcode `0.8.0` | đọc version từ `Cargo.lock` (`lockedZvecVersion()` trong `rust/scripts/npm-release-smoke.mjs`) |
| `JiebaTokenizer: jieba_dict_dir not configured` | payload không có dict; zvec 0.8.1 bắt buộc có | `stageZvecRuntime` stage `native/prebuilt/jieba-dict` → `lib/data/jieba_dict` |
| `Package the Linux CPU candidate` fail: thiếu `target/cpu/release/zg` | `pack-platform --no-build --cpu-only` tìm sai layout | truyền `--binary` tường minh |
| `Default CUDA package did not report CPU fallback` | `e2e --cpu-only` dành cho payload **có** CUDA | dùng `--cpu-package` cho payload CPU-only (workflow tự chọn theo `variant`) |
| `version 'GLIBC_2.39' not found` trên máy người dùng | host cũ hơn sàn | báo người dùng nâng cấp, hoặc hạ sàn bằng cách build trong `ubuntu:20.04` (xem §8) |
| Cài xong nhưng `zg` báo lỗi thiếu `.so` | làm phẳng cấu trúc `bin/` + `lib/` khi đóng gói | giữ nguyên layout; `RUNPATH` là `$ORIGIN:$ORIGIN/../lib` |
| `release.yml` fail ngay khi dispatch | thiếu `permissions` cho job gọi workflow con | job `native` cần `permissions: { contents: read }` |
| Khi cài in `curl: (22) … 404` | repo chỉ có prerelease nên `/releases/latest` trả 404 (đúng), nhưng curl in lỗi ra stderr | đã sửa: tag được resolve qua `release_tag()` có `2>/dev/null` |
| Hash tarball đổi sau mỗi lần chạy lại | hai nguồn: (a) `crates/zg/build.rs:133` nhúng `buildTimestamp` = giờ hiện tại trừ khi có `SOURCE_DATE_EPOCH`; (b) `tar -czf` để gzip ghi mtime vào header | bình thường, chỉ ảnh hưởng audit. Luôn upload `SHA256SUMS` cùng tarball. Muốn tái lập từng byte: đặt `SOURCE_DATE_EPOCH=<epoch của commit>` khi build và dùng `tar --mtime=@$SOURCE_DATE_EPOCH --use-compress-program='gzip -9n'`, rồi build 2 lần để xác nhận hash trùng |

## 7. Trình tự bên trong `release.yml`

```
native (native.yml)            → artifact native-sdk-linux
  └─ build (rust-package-build) → artifact rust-native-linux-x64-gnu (.tgz)
       └─ release
            ├─ resolve tag/version (tag phải bắt đầu bằng "v")
            ├─ release-archive.mjs → dist/release/*.tar.gz + SHA256SUMS
            ├─ cp install.sh vào dist/release, bổ sung dòng sha256 cho install.sh
            ├─ cài thử: ZG_INSTALL_BASE_URL=file://$PWD/dist/release sh install.sh
            ├─ chạy zg --version và zg --rg
            └─ gh release create/edit (--prerelease nếu version có "-") + upload
```

## 8. glibc: sàn được đo thế nào, muốn hạ thì làm gì

Sàn = symbol version GLIBC cao nhất mà ELF tham chiếu:

```sh
objdump -T bin/zg | grep -oE 'GLIBC_[0-9.]+' | sort -uV | tail -1
objdump -T lib/libzvec_c_api.so | grep -oE 'GLIBC_[0-9.]+' | sort -uV | tail -1
```

Số đo thực tế (cùng commit, cùng SDK 2.31):

| Container build binary | Sàn | Ubuntu 20.04 (2.31) | 22.04 (2.35) | 24.04 (2.39) |
|---|---|---|---|---|
| `ubuntu:24.04` | 2.39 | ✗ | ✗ | ✓ |
| `ubuntu:20.04` | 2.30 | ✓ | ✓ | ✓ |

glibc tương thích **một chiều**: build trên cũ chạy được trên mới; build trên mới
không chạy trên cũ. Muốn hạ sàn: đổi container build binary sang `ubuntu:20.04`, hạ
`minGlibc` trong `rust/npm/platforms.json` và `--max` trong `rust/scripts/check-glibc.py`,
rồi chạy lại Bước 2 để xác nhận. Các `pidfd_*` của Rust std là weak symbol nên khi
link trên glibc cũ, runtime thiếu sẽ tự fallback.

## 9. Thu hồi một phát hành

```sh
gh release delete v0.4.0-rc.4 -R Masiss/zvec-grep --yes
git tag -d v0.4.0-rc.4
git push origin :refs/tags/v0.4.0-rc.4
```

Sau khi xoá tag, `install.sh` sẽ không tải được version đó nữa. Không sửa lại asset
của release đã phát hành; hãy phát hành version mới.

## 10. Chạy lại khi cần cập nhật asset

`release.yml` an toàn khi chạy lại với cùng tag:

- Nếu release đã tồn tại → `gh release edit` (cập nhật tiêu đề/notes) rồi
  `gh release upload --clobber` (ghi đè asset cùng tên).
- Nếu run trước chết giữa chừng, tag có thể đã được tạo; chạy lại là đủ, không cần xoá.
- Chỉ xoá tag/release khi thực sự bỏ version đó (xem §9).

Lưu ý: tarball **không** tái lập từng byte (gzip nhúng mtime), nên hash sẽ khác sau
mỗi lần chạy lại. Vì vậy `SHA256SUMS` và tarball phải luôn được cập nhật cùng nhau —
workflow làm việc này trong một lần chạy.

## 11. Checklist nhanh

```sh
git status --short                 # rỗng
grep -m1 '^version' rust/Cargo.toml
cd rust && node --test scripts/npm-local.test.mjs scripts/release-archive.test.mjs npm/meta/install.test.cjs
cd .. && gh workflow run rust-publish.yml -R Masiss/zvec-grep --ref main \
  -f publish=false -f cuda=false -f platform=linux-x64-gnu -f variant=cpu -f dist_tag=rust-canary
# chờ xanh → merge → phát hành
git push origin HEAD:main
gh workflow run release.yml -R Masiss/zvec-grep --ref main -f tag=v<version> -f draft=false
gh release view v<version> -R Masiss/zvec-grep --json assets --jq '.assets[].name'
curl -fsSL https://raw.githubusercontent.com/Masiss/zvec-grep/main/install.sh | sh
zg --version
```

## 12. Tham chiếu

| Nội dung | Đường dẫn |
|---|---|
| Quy trình | `docs/release/HUONG-DAN-PHAT-HANH.md` (tài liệu này) |
| Bằng chứng lần rc.4 | `docs/rag/receipts/rc4-qualification-20261207/FINAL-REPORT.md` |
| Workflow phát hành | `.github/workflows/release.yml` |
| Workflow build | `.github/workflows/rust-package-build.yml` |
| Workflow SDK | `.github/workflows/native.yml` |
| Đóng archive | `rust/scripts/release-archive.mjs` (+ `release-archive.test.mjs`) |
| Trình cài | `install.sh` |
| Khai báo nền tảng | `rust/npm/platforms.json` |
