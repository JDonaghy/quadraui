-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function st(t) return { spans = { { text = t } } } end
local findings = app.input.findings
local opts = { "keep", "drop", "defer" }
local choice = {}
local fields = {}
for i, f in ipairs(findings) do
  choice[f.id] = 1
  fields[i] = {
    id = "f:" .. f.id,
    label = st(f.id .. " [" .. f.severity .. "] " .. f.title),
    kind = { SegmentedControl = { options = opts, selected_idx = 0 } },
  }
end
fields[#fields + 1] = {
  id = "actions",
  label = st(""),
  kind = { ButtonRow = { buttons = { { id = "submit", label = "Submit" } } } },
}
local form = ui.widget("form", { id = "triage", fields = fields })
app.screen("triage")

form:on("Form", function(p)
  local ev = p[2]
  if ev.SegmentedControlChanged then
    local id = ev.SegmentedControlChanged.id:sub(3)
    choice[id] = ev.SegmentedControlChanged.selected_idx + 1
    for _, f in ipairs(fields) do
      if f.id == ev.SegmentedControlChanged.id then
        f.kind.SegmentedControl.selected_idx = ev.SegmentedControlChanged.selected_idx
      end
    end
    form:set({ fields = fields })
  elseif ev.ButtonClicked and ev.ButtonClicked.id == "submit" then
    local out = { keep = {}, drop = {}, defer = {} }
    for _, f in ipairs(findings) do
      table.insert(out[opts[choice[f.id]]], f.id)
    end
    app.submit(out)
  end
end)
