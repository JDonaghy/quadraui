-- hello.lua: the script half of quadraui-lua's example host
-- (quadraui-lua/examples/host.rs).
--
-- Builds a menu bar, a file list, a details table and a status bar
-- through the generic `ui.widget(kind, props)` builder, then wires them
-- together with plain Lua callbacks:
--   - selecting a row in the list updates the status bar;
--   - double-clicking a row asks the host to open a dialog
--     (`app.show_dialog`, installed by host.rs itself -- not part of
--     the generic `ui` global, since placing that dialog is the host's
--     job, not this script's).

local function span(text, fg, bg)
    return {
        text = text,
        fg = fg,
        bg = bg,
        bold = false,
        italic = false,
        underline = false,
    }
end

local INK = { r = 220, g = 220, b = 220, a = 255 }
local PAPER = { r = 0, g = 0, b = 0, a = 0 }

local function styled(text)
    return { spans = { span(text, INK, PAPER) } }
end

local files = {
    { name = "README.md", size = "4.2 KB" },
    { name = "Cargo.toml", size = "1.1 KB" },
    { name = "src/lib.rs", size = "18.0 KB" },
    { name = "src/main.rs", size = "2.4 KB" },
}

local menu = ui.widget("menu_bar", {
    id = "menu",
    items = {
        { id = "file", label = "&File" },
        { id = "help", label = "&Help" },
    },
})

local function list_items()
    local items = {}
    for _, file in ipairs(files) do
        items[#items + 1] = { text = styled(file.name) }
    end
    return items
end

local list = ui.widget("list", {
    id = "files",
    items = list_items(),
    selected_idx = 0,
})

local function table_rows()
    local rows = {}
    for _, file in ipairs(files) do
        rows[#rows + 1] = { cells = { styled(file.name), styled(file.size) } }
    end
    return rows
end

local details = ui.widget("data_table", {
    id = "details",
    columns = {
        { title = "File" },
        { title = "Size" },
    },
    rows = table_rows(),
})

local STATUS_FG = { r = 230, g = 230, b = 230, a = 255 }
local STATUS_BG = { r = 20, g = 20, b = 20, a = 255 }

-- A non-empty placeholder, not `{}`: mlua's table -> JSON bridge can't
-- tell an empty Lua table apart from an empty JSON object, so an empty
-- array has to stay non-empty here to decode as the array
-- `StatusBar::right_segments` needs.
local BRANDING = { text = "quadraui-lua", fg = STATUS_FG, bg = STATUS_BG }

local status = ui.widget("status_bar", {
    id = "status",
    left_segments = {
        { text = "Ready", fg = STATUS_FG, bg = STATUS_BG },
    },
    right_segments = { BRANDING },
})

local function set_status(text)
    status:set({
        left_segments = { { text = text, fg = STATUS_FG, bg = STATUS_BG } },
        right_segments = { BRANDING },
    })
end

-- `list` reports every event under the one "List" kind tag, carrying
-- `[widget_id, inner_event]` -- see quadraui-lua's `events::dispatch`.
list:on("List", function(ev)
    local inner = ev[2]
    if inner.SelectionChanged then
        local idx = inner.SelectionChanged.idx
        list:set({ selected_idx = idx })
        local file = files[idx + 1]
        if file then
            set_status("Selected " .. file.name .. " (" .. file.size .. ")")
        end
    elseif inner.ItemDoubleClicked then
        local file = files[inner.ItemDoubleClicked.idx + 1]
        if file then
            app.show_dialog("File Details", file.name .. " -- " .. file.size)
        end
    end
end)
