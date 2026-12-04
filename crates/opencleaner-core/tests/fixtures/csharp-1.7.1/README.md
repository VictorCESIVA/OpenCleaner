# C# 1.7.1 interoperability fixtures

These files were produced on Windows x64 from the preserved C# 1.7.1 build
(`artifacts/OpenCleaner-1.7.1-smart-clean/OpenCleaner.Core.dll`), not by Rust.

- `transactions.db`: SQLite schema created by `TransactionManager` (schema
  version 1), with one pending and one committed transaction and one operation.
- `backup-sandbox/Backups/2026-11-17/<id>/`: an encrypted `OCBK0001` payload and
  PascalCase `metadata.json` with an HMAC signature.
- `backup-sandbox/keys/backup.key`: the original DPAPI-protected key. It only
  decrypts for the Windows account that created the fixture.
- `backup-sandbox/keys/backup.key.recovery` and `recovery-code.txt`: the C#
  recovery envelope and code.
- `backup-sandbox/key.raw`: the raw 64-byte key, included only so the test
  suite can protect it with the current account's DPAPI and run
  `verify/restore` under another Windows user or CI. It is test material.

The tests copy the fixture to a temporary directory before any restore or
corruption test; the committed source and backup storage are never modified by
the tests.
