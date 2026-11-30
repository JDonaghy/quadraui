-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function st(t) return { spans = { { text = t } } } end
local inp = app.input
local choice, note = 0, ""

local function order_text(order)
  local parts = {}
  for i, n in ipairs(order) do parts[i] = "#" .. n end
  return table.concat(parts, " → ")
end

local function fields()
  local f = { { id = "q", label = st(inp.question), kind = "Label" } }
  for _, opt in ipairs(inp.options) do
    f[#f + 1] = { id = "order:" .. opt.key, label = st(opt.key .. ":"), kind = { ReadOnly = { value = st(order_text(opt.order)) } } }
    f[#f + 1] = { id = "why:" .. opt.key, label = st(""), kind = { ReadOnly = { value = st(opt.rationale) } } }
  end
  f[#f + 1] = { id = "choice", label = st("Choose"), kind = { SegmentedControl = { options = { "Option A", "Option B" }, selected_idx = choice } } }
  f[#f + 1] = { id = "note", label = st("Note"), kind = { TextInput = { value = note, placeholder = "Note (optional)" } } }
  f[#f + 1] = { id = "act", label = st(""), kind = { ButtonRow = { buttons = { { id = "confirm", label = "Confirm" } } } } }
  return f
end

local form = ui.widget("form", { id = "order", fields = fields() })
app.screen("order")

form:on("Form", function(p)
  local ev = p[2]
  if ev.SegmentedControlChanged then
    choice = ev.SegmentedControlChanged.selected_idx
  elseif ev.TextInputChanged then
    note = ev.TextInputChanged.value
  elseif ev.ButtonClicked and ev.ButtonClicked.id == "confirm" then
    app.submit({ choice = choice == 0 and "A" or "B", note = note })
    return
  else
    return
  end
  form:set({ fields = fields() })
end)
