/**
 * A deliberately tiny Markdown-to-HTML renderer — just enough of the
 * subset an AI chat reply actually uses (bold, inline code, bullet
 * lists, paragraphs) to prove the assistant panel renders real
 * markdown rather than dumping raw text. Not a CommonMark engine.
 */
function escapeHtml(s: string): string {
  const div = document.createElement("div");
  div.textContent = s;
  return div.innerHTML;
}

function renderInline(text: string): string {
  let out = escapeHtml(text);
  out = out.replace(/`([^`]+)`/g, '<code class="md-code">$1</code>');
  out = out.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
  out = out.replace(/(?<!\*)\*([^*]+)\*(?!\*)/g, "<em>$1</em>");
  return out;
}

export function renderMarkdown(source: string): string {
  const lines = source.split("\n");
  const blocks: string[] = [];
  let listBuffer: string[] = [];

  const flushList = () => {
    if (listBuffer.length > 0) {
      blocks.push(`<ul class="md-list">${listBuffer.map((li) => `<li>${renderInline(li)}</li>`).join("")}</ul>`);
      listBuffer = [];
    }
  };

  let paraBuffer: string[] = [];
  const flushPara = () => {
    if (paraBuffer.length > 0) {
      blocks.push(`<p class="md-p">${renderInline(paraBuffer.join(" "))}</p>`);
      paraBuffer = [];
    }
  };

  for (const rawLine of lines) {
    const line = rawLine.trim();
    const bullet = /^[-*]\s+(.*)$/.exec(line);
    if (bullet) {
      flushPara();
      listBuffer.push(bullet[1]);
      continue;
    }
    flushList();
    if (line.length === 0) {
      flushPara();
      continue;
    }
    paraBuffer.push(line);
  }
  flushList();
  flushPara();

  return blocks.join("");
}
