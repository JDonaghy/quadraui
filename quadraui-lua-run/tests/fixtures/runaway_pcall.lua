-- A `pcall` around the runaway loop must not let it swallow the
-- instruction-limit error forever: each inner call still runs long
-- enough to hit the limit, `pcall` catches that one error, and the
-- outer loop retries -- the limit has to become un-swallowable once hit,
-- or this never terminates.
while true do
    pcall(function()
        while true do
        end
    end)
end
