/**
 * What an employee may see while a reply is still streaming. The server streams
 * the model's raw protocol text ({"tool":…} / {"done":true,"summary":"…"}), and
 * some models put their thinking in front of it, so only the summary is shown.
 */
export function visibleStreamText(raw: string): string {
  const body = raw.replace(/^[\s\S]*<\/think[^>]*>/, "").trimStart();
  if (!body.startsWith("{")) return "";
  const match = body.match(/"summary"\s*:\s*"((?:[^"\\]|\\.)*)/);
  if (!match) return "";
  try {
    // Drop an escape sequence that is only half received.
    return JSON.parse(`"${match[1].replace(/\\u[0-9a-fA-F]{0,3}$/, "")}"`) as string;
  } catch {
    return "";
  }
}
