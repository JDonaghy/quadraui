-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function st(t) return { spans = { { text = t } } } end
local crates = app.input.crates
local marked = {}
for _, key in ipairs(app.input.preselected or {}) do marked[key] = true end

local keys = {}
local function rows()
  local out = {}
  for ci, c in ipairs(crates) do
    out[#out + 1] = { path = { ci - 1 }, indent = 0, text = st(c.name), is_expanded = true }
    for fi, f in ipairs(c.files) do
      local key = c.name .. "/" .. f
      keys[(ci - 1) .. ":" .. (fi - 1)] = key
      out[#out + 1] = { path = { ci - 1, fi - 1 }, indent = 1, text = st((marked[key] and "[x] " or "[ ] ") .. f) }
    end
  end
  out[#out + 1] = { path = { #crates }, indent = 0, text = st("Done") }
  return out
end

local tree = ui.widget("tree", {
  id = "files",
  rows = rows(),
  selection_mode = "Single",
  style = { indent = 2, show_chevrons = true, chevron_expanded = "v", chevron_collapsed = ">" },
})
app.screen("files")

tree:on("Tree", function(p)
  local ev = p[2]
  local path = (ev.RowClicked and ev.RowClicked.path) or (ev.RowActivated and ev.RowActivated.path)
  if not path then return end
  if #path == 1 and path[1] == #crates then
    local out = {}
    for key in pairs(marked) do out[#out + 1] = key end
    table.sort(out)
    app.submit({ files = out })
  elseif #path == 2 then
    local key = keys[path[1] .. ":" .. path[2]]
    marked[key] = (not marked[key]) or nil
    tree:set({ rows = rows() })
  end
end)
