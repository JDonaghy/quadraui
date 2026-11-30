-- The "in a callback" form of the instruction-count guard: the switch
-- itself builds fine, but toggling it runs forever.

local sw = ui.widget("switch", { id = "sw", value = false })
app.screen("sw")

sw:on("SwitchToggled", function(_)
    while true do
    end
end)
