-- Reference screen for this task: what the mock model replies with, and
-- proof that check.json is satisfiable through the real widget API.
local function st(t) return { spans = { { text = t } } } end
local inp = app.input
local function index_of(list, value)
  for i, v in ipairs(list) do if v == value then return i - 1 end end
  return 0
end
local title, err = "", nil
local repo = index_of(inp.repos, inp.default_repo)
local prio = index_of(inp.priorities, inp.default_priority)
local repo_opts = {}
for i, r in ipairs(inp.repos) do repo_opts[i] = st(r) end

local function fields()
  local f = {
    { id = "title", label = st("Title"), validation = err and { Error = err } or nil,
      kind = { TextInput = { value = title, placeholder = "Issue title" } } },
    { id = "repo", label = st("Repo"), kind = { Dropdown = { options = repo_opts, selected_idx = repo } } },
    { id = "prio", label = st("Priority"), kind = { SegmentedControl = { options = inp.priorities, selected_idx = prio } } },
    { id = "act", label = st(""), kind = { ButtonRow = { buttons = { { id = "create", label = "Create" } } } } },
  }
  if err then table.insert(f, 2, { id = "err", label = st(err), kind = "Label" }) end
  return f
end

local form = ui.widget("form", { id = "new-issue", fields = fields() })
app.screen("new-issue")

form:on("Form", function(p)
  local ev = p[2]
  if ev.TextInputChanged then
    title = ev.TextInputChanged.value
  elseif ev.DropdownChanged then
    repo = ev.DropdownChanged.selected_idx
  elseif ev.SegmentedControlChanged then
    prio = ev.SegmentedControlChanged.selected_idx
  elseif ev.ButtonClicked and ev.ButtonClicked.id == "create" then
    local t = title:match("^%s*(.-)%s*$")
    if t == "" then
      err = "Title is required"
    elseif #t > inp.max_title_length then
      err = "Title is too long"
    else
      app.submit({ title = t, repo = inp.repos[repo + 1], priority = inp.priorities[prio + 1] })
      return
    end
  else
    return
  end
  form:set({ fields = fields() })
end)
