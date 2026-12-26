# ferb

Tests a Windows app out of sight, while you keep working on the same PC. The command is `ferb`.

```powershell
ferb run --timeout 40 -- python my_test.py
```

The test, and every app it starts, runs on a desktop that Windows never shows. It cannot take your focus or your keys. When the test ends, runs out of time or is killed, all that it started is stopped.

| The test exits with | ferb says | ferb exits with |
|---|---|---|
| 0 | `PASS` | 0 |
| 77 | `NOT COUNTED`: it could not check anything | 77 |
| anything else, or its time is up | `FAIL` | 1 |
| it did not run at all | an error | 2 |

## What it cannot do yet

- Windows gives no mouse to a desktop that is not shown: `SetCursorPos` and `SendInput` fail there. Messages sent to a window (`PostMessage`) work, and so does taking its picture with `PrintWindow`. A pointer for tests comes next.
- The clipboard is shared with your desktop. A test that copies something replaces what you had copied.
- `.cmd` and `.bat` files need `cmd /c` in front.

It needs no administrator rights, installs nothing and does not touch other processes.

## Build

```powershell
cargo install --path .
```

MIT licensed.
