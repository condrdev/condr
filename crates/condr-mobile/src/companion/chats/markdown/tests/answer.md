## Why the reader stalls

The **reader thread** holds `lock_pane` while it *parses*, so the [writer](https://example.com/a/b) waits. 读线程拿着锁解析，写线程只能等：https://example.com/issues/42。

- First, `TerminalRuntime::start_thread` takes the lock
- Then the **monitor** asks for it
  - nested: ~~never~~ released on `Exited`

    with a paragraph of its own
- [x] measured 🙂
- [ ] fixed

```rust
fn poll(&mut self) -> Option<Frame> {
    let guard = self.pane.lock().unwrap_or_else(|e| e.into_inner());

    guard.frames.iter().filter(|f| f.revision > self.seen).last().cloned()
}
```

| File | Change | Lines |
| --- | :---: | ---: |
| `reader.rs` | drop the lock **before** parsing | 12 |
| `monitor.rs` | take a snapshot | 40 |

1. Run `cargo test -p condr-core`
2. Watch the trace for a second
   ```
   CONDR_LOG=trace condr server run
   ```

> The final frame is never dropped.
> > Not even the last one.

***

Setext title
------------

Hard break  
and an ![image](https://example.com/i.png), <kbd>html</kbd> and the end.
