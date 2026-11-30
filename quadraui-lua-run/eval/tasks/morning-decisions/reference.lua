-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function st(t) return { spans = { { text = t } } } end
local items = app.input.needs_decision
local opts = { "approve", "reject", "later" }
local choice = {}
local fields = {}
for i, item in ipairs(items) do
  choice[i] = 3
  fields[#fields + 1] = {
    id = "item:" .. i,
    label = st(item.id .. " " .. item.title),
    kind = { SegmentedControl = { options = opts, selected_idx = 2 } },
  }
  fields[#fields + 1] = { id = "q:" .. i, label = st("   " .. item.question), kind = "Label" }
end
fields[#fields + 1] = { id = "act", label = st(""), kind = { ButtonRow = { buttons = { { id = "done", label = "Done" } } } } }
local form = ui.widget("form", { id = "decide", fields = fields })
app.screen("decide")

form:on("Form", function(p)
  local ev = p[2]
  if ev.SegmentedControlChanged then
    local i = tonumber(ev.SegmentedControlChanged.id:match("^item:(%d+)$"))
    if i then
      choice[i] = ev.SegmentedControlChanged.selected_idx + 1
      fields[2 * i - 1].kind.SegmentedControl.selected_idx = choice[i] - 1
      form:set({ fields = fields })
    end
  elseif ev.ButtonClicked and ev.ButtonClicked.id == "done" then
    local out = {}
    for i, item in ipairs(items) do out[item.id] = opts[choice[i]] end
    app.submit(out)
  end
end)
