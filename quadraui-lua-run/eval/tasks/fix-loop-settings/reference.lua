-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function st(t) return { spans = { { text = t } } } end
local inp = app.input
local cur = inp.current
local range = inp.max_fix_rounds_range
local rounds, auto = cur.max_fix_rounds, cur.auto_merge
local model_idx = 0
local model_opts = {}
for i, m in ipairs(inp.models) do
  model_opts[i] = st(m)
  if m == cur.review_model then model_idx = i - 1 end
end

local function fields()
  return {
    { id = "rounds", label = st("Max fix rounds"),
      kind = { NumberInput = { id = "rounds", min = range.min, max = range.max, step = 1, value = rounds } } },
    { id = "model", label = st("Review model"), kind = { Dropdown = { options = model_opts, selected_idx = model_idx } } },
    { id = "auto", label = st("Auto-merge"), kind = { Toggle = { value = auto } } },
    { id = "act", label = st(""), kind = { ButtonRow = { buttons = { { id = "save", label = "Save" } } } } },
  }
end

local form = ui.widget("form", { id = "settings", fields = fields() })
app.screen("settings")

form:on("Form", function(p)
  local ev = p[2]
  if ev.NumberChanged then
    rounds = ev.NumberChanged.value
  elseif ev.NumberCommitted then
    rounds = ev.NumberCommitted.value
  elseif ev.DropdownChanged then
    model_idx = ev.DropdownChanged.selected_idx
  elseif ev.ToggleChanged then
    auto = ev.ToggleChanged.value
  elseif ev.ButtonClicked and ev.ButtonClicked.id == "save" then
    app.submit({ max_fix_rounds = math.floor(rounds), review_model = inp.models[model_idx + 1], auto_merge = auto })
    return
  else
    return
  end
  form:set({ fields = fields() })
end)
