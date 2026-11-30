-- `coroutine` is not part of the sandboxed standard library at all (see
-- `sandbox.rs`'s module doc for why) -- the global must be plain `nil`.
coroutine.create(function() end)
