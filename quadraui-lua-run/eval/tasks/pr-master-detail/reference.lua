-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function st(t) return { spans = { { text = t } } } end
local prs = app.input.prs

local rows = {}
for i, pr in ipairs(prs) do
  rows[i] = { cells = { st("#" .. pr.number), st(pr.title), st(pr.checks), st(pr.review) } }
end
local table_w = ui.widget("data_table", {
  id = "prs",
  selected_idx = 0,
  columns = {
    { title = "PR", width = { FixedCells = 7 } },
    { title = "Title" },
    { title = "Checks", width = { FixedCells = 9 } },
    { title = "Review", width = { FixedCells = 9 } },
  },
  rows = rows,
})

local current
local detail = ui.widget("form", { id = "detail", fields = { { id = "placeholder", label = st(""), kind = "Label" } } })

local function open(i)
  current = prs[i]
  detail:set({ fields = {
    { id = "title", label = st("Title"), kind = { ReadOnly = { value = st(current.title) } } },
    { id = "checks", label = st("Checks"), kind = { ReadOnly = { value = st(current.checks) } } },
    { id = "review", label = st("Review"), kind = { ReadOnly = { value = st(current.review) } } },
    { id = "body", label = st("Body"), kind = { ReadOnly = { value = st(current.body) } } },
    { id = "act", label = st(""), kind = { ButtonRow = { buttons = {
      { id = "merge", label = "Merge" }, { id = "back", label = "Back" } } } } },
  } })
  app.screen("detail")
end

table_w:on("DataTable", function(p)
  local ev = p[2]
  if ev.RowSelected then
    table_w:set({ selected_idx = ev.RowSelected.idx })
  elseif ev.RowActivated then
    open(ev.RowActivated.idx + 1)
  elseif ev.RowDoubleClicked then
    open(ev.RowDoubleClicked.idx + 1)
  end
end)

detail:on("Form", function(p)
  local ev = p[2]
  if ev.ButtonClicked then
    if ev.ButtonClicked.id == "merge" then
      app.submit({ merge = current.number })
    else
      app.screen("prs")
    end
  end
end)

app.screen("prs")
