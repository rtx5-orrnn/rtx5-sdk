# Vendored AsyncAPI validation schema

`3.0.0.schema.json` is vendored solely for deterministic, offline contract
validation. It is the official AsyncAPI 3.0.0 JSON Schema from
[`asyncapi/spec-json-schemas`](https://github.com/asyncapi/spec-json-schemas),
pinned to commit `61cc6add7cf3467f56d1fbb55b1a2b78b4ae6323`:

`https://raw.githubusercontent.com/asyncapi/spec-json-schemas/61cc6add7cf3467f56d1fbb55b1a2b78b4ae6323/schemas/3.0.0.json`

The upstream byte-for-byte SHA-256 is
`1786a007ac00344a8f529e5a6fc5db786b0be6757e0b94a8b95a8a6a52b7fe9a`.
The vendored file has one final LF added for repository text-file hygiene; its
SHA-256 is
`5b6c3bf61711ae6b0110dad0452767f2cf7dfaceee48347ca1e1ae82224c7ec5`.
After ignoring that final LF, the contents are identical.

The upstream project licenses this schema under Apache License 2.0. The
corresponding pinned license text is retained as `LICENSE` in this directory.
Do not replace either file from an unpinned branch or at test runtime.
