-- A runaway loop in the script's own top-level execution -- the
-- instruction-count limit must abort this well short of hanging the
-- process. See `select_submit.lua`'s own sibling test for the callback
-- form of the same guard.
while true do
end
