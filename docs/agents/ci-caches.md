# CI caches

Read this before changing [the CI workflow](../../.github/workflows/ci.yml), the
[native environment action](../../.github/actions/setup-native-test-environment/action.yml),
or the scripts below. A stale cache can make a broken change pass, so every rule
here prefers a slower run to a wrong one. Release builds use none of these caches:
they install packages from the archive and reuse only outputs of release runs.

## Native package tree

[`native-package-tree.mjs`](../../scripts/native-package-tree.mjs) records what
`apt-get install` changed on a runner image and replays it on the same image.

- GitHub hosts runners on more than one cloud, and one image version can carry
  different preinstalled packages on each. The key therefore covers the initial
  dpkg status as well.
- Changes are found by ctime, because dpkg restores mtimes.
- Files that belong to one machine or a running process are never captured. An
  install that changes the account databases cannot be cached.
- An unusable archive falls back to apt while the machine is still untouched. A
  failure after writing starts fails the job.
- Raise `tree_version` in the action to discard every stored tree.

## Cargo build outputs

[`native-build-fingerprint.mjs`](../../scripts/native-build-fingerprint.mjs)
hashes the tools, headers, startup objects, and exported library symbols that
`target/` depends on, because Cargo does not notice when system files change. A
failed probe selects a key for the whole runner image.

[`renderer-build-freshness.mjs`](../../scripts/renderer-build-freshness.mjs)
restores source modification times, because a checkout renews them and Cargo then
rebuilds everything.

- Only files whose content matches the record regain their time. The time comes
  from the run that built the outputs, never from a constant.
- An added, deleted, renamed, or retyped input restores nothing, since a new path
  can change a build without touching a file that Cargo watches. Neither does a
  change to a manifest or `build.rs`.
- Files not listed as unrelated count as inputs.
- A record is valid only for the exact outputs it was written with.

## Compiled shaders

[`shader-cache.mjs`](../../scripts/shader-cache.mjs) gives each CPU model its own
directory. Mesa compiles llvmpipe shaders for the exact host CPU but does not
include it in its cache key, so a shared directory could supply unsupported
instructions.
