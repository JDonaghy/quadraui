#!/usr/bin/env bash
# comment
greet() {
  local name="$1"
  echo "Hello ${name}" > /dev/null
}

for f in *.txt; do
  if [[ -f "$f" ]]; then
    greet 'world' && cat "$f" | wc -l
  fi
done
export COUNT=42
