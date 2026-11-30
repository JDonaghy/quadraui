-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function span(text, rgb)
  return { text = text, fg = rgb and { r = rgb[1], g = rgb[2], b = rgb[3], a = 255 } or nil }
end
local GREEN, RED = { 80, 200, 80 }, { 220, 80, 80 }
local inp = app.input

local fields = {
  { id = "action", label = { spans = { span(inp.action) } }, kind = "Label" },
  { id = "path", label = { spans = { span("File: " .. inp.path) } }, kind = "Label" },
}
local n = 0
for line in (inp.diff .. "\n"):gmatch("(.-)\n") do
  n = n + 1
  local first = line:sub(1, 1)
  local colour = (first == "+" and GREEN) or (first == "-" and RED) or nil
  fields[#fields + 1] = { id = "line:" .. n, label = { spans = { span(line, colour) } }, kind = "Label" }
end
fields[#fields + 1] = {
  id = "act",
  label = { spans = { span("") } },
  kind = { ButtonRow = { buttons = { { id = "apply", label = "Apply" }, { id = "cancel", label = "Cancel" } } } },
}

local form = ui.widget("form", { id = "confirm", fields = fields })
app.screen("confirm")

form:on("Form", function(p)
  local ev = p[2]
  if ev.ButtonClicked then
    if ev.ButtonClicked.id == "apply" then
      app.submit({ apply = true, path = inp.path })
    else
      app.cancel()
    end
  end
end)
