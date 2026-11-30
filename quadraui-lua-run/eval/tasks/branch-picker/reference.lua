-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function st(t) return { spans = { { text = t } } } end
local branches = app.input.branches
local shown = {}

local function items_for(query)
  shown = {}
  local items = {}
  local q = query:lower()
  for _, b in ipairs(branches) do
    if q == "" or b.name:lower():find(q, 1, true) then
      shown[#shown + 1] = b.name
      items[#items + 1] = { text = st(b.name), detail = st(b.last_commit) }
    end
  end
  return items
end

local palette = ui.widget("palette", {
  id = "pick",
  title = "Rebase onto",
  query = "",
  selected_idx = 0,
  items = items_for(""),
})
app.screen("pick")

palette:on("Palette", function(p)
  local ev = p[2]
  if ev.QueryChanged then
    palette:set({ query = ev.QueryChanged.value, items = items_for(ev.QueryChanged.value), selected_idx = 0 })
  elseif ev.SelectionChanged then
    palette:set({ selected_idx = ev.SelectionChanged.idx })
  elseif ev.ItemConfirmed then
    local name = shown[ev.ItemConfirmed.idx + 1]
    if name then app.submit({ branch = name }) end
  elseif ev.Closed then
    app.cancel()
  end
end)
