-- A findings table: Down arrow moves the selection, Enter submits the
-- selected row's decision. Exercises the full interactive path a real
-- agent screen uses: a retained `list`, an event callback, `app.submit`.

local function span(text)
    return {
        text = text,
        fg = { r = 220, g = 220, b = 220, a = 255 },
        bg = { r = 0, g = 0, b = 0, a = 0 },
        bold = false,
        italic = false,
        underline = false,
    }
end

local findings = { "keep.txt", "drop.txt", "defer.txt" }
local items = {}
for i, name in ipairs(findings) do
    items[i] = { text = { spans = { span(name) } } }
end

local list = ui.widget("list", {
    id = "findings",
    items = items,
    selected_idx = 0,
})

app.screen("findings")

list:on("List", function(ev)
    local inner = ev[2]
    if inner.SelectionChanged then
        list:set({ selected_idx = inner.SelectionChanged.idx })
    elseif inner.ItemActivated then
        app.submit({ decision = "keep", file = findings[inner.ItemActivated.idx + 1] })
    end
end)
