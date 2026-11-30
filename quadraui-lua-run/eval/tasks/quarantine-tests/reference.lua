-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function st(t) return { spans = { { text = t } } } end
local tests = app.input.tests
local on = {}
local fields = {}
for i, t in ipairs(tests) do
  on[i] = false
  fields[i] = {
    id = "t" .. i,
    label = st(string.format("%-32s %d/%d", t.name, t.failures, t.runs)),
    kind = { Toggle = { value = false } },
  }
end
fields[#fields + 1] = {
  id = "act",
  label = st(""),
  kind = { ButtonRow = { buttons = { { id = "go", label = "Quarantine" } } } },
}
local form = ui.widget("form", { id = "quarantine", fields = fields })
app.screen("quarantine")

form:on("Form", function(p)
  local ev = p[2]
  if ev.ToggleChanged then
    local i = tonumber(ev.ToggleChanged.id:sub(2))
    on[i] = ev.ToggleChanged.value
    fields[i].kind = { Toggle = { value = on[i] } }
    form:set({ fields = fields })
  elseif ev.ButtonClicked and ev.ButtonClicked.id == "go" then
    local out = {}
    for i, t in ipairs(tests) do
      if on[i] then out[#out + 1] = t.name end
    end
    app.submit({ quarantine = out })
  end
end)
