-- comment
local M = {}

function M.greet(name)
  if name ~= nil and true then
    print("Hello " .. name, 42, 1.5)
  end
  for i = 1, 10 do
    string.format("%d", i)
  end
  return #name
end

return M
