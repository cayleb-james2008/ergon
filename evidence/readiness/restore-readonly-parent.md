# Restore inside Docker (parent folder not writable)

Reproduces the Docker case: data folder owned by uid 10001, its parent owned by root.
Run as uid 10001 with `setpriv`, debug binary of this branch.

```
backup  --data /tmp/rt/vol/data --out /tmp/rt/vol/data/b.zip   -> PASS (1 files)
(memory.md changed to "changed")
restore b.zip --data /tmp/rt/vol/data --force                  -> PASS restored 1 files (verified on disk)
cat memory.md                                                  -> hello
```

Before the fix this failed with `create staging directory: Permission denied`.
