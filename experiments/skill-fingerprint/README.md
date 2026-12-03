# Skill fingerprint experiment

Run on 2026-12-03. It tests whether a copied skill folder can be matched to its source repository, and to a past version of it, with no lock file.

- `scan.sh <label> <skills dir>...` lists every file in every skill folder with two git blob hashes: the raw bytes, and the content with Windows line endings converted.
- `versions.sh <repo clone> <file of folder paths>` prints, for each folder, every commit on the main branch that changed it and the file hashes at that commit.

The repositories were cloned with `git clone --filter=blob:none --no-checkout`, so no file contents were downloaded and no GitHub API request was made. The matching itself was done in a throwaway script and is not kept here; the method and the results are in "Experiment 2" of `../../concepts_brief.md`.
