import type { ChatMessageEntry } from "./v050";

/**
 * A send that was cut off is not a send that failed: after a restart or a dropped link the server may have it
 * and still be working. Telling the person to send it again then runs it twice, so look first.
 * `asked` is how often this chat already held these words. Resolves to the saved chat, or null if it never arrived.
 */
export async function answerAfterCutOff(
  read: () => Promise<ChatMessageEntry[] | null>,
  text: string,
  asked: number,
  wait: () => Promise<void> = () => new Promise((r) => setTimeout(r, 3000)),
): Promise<ChatMessageEntry[] | null> {
  let got: ChatMessageEntry[] | null = null;
  // Reads are 3 s apart: about a minute for the server to come back, ten for it to finish.
  for (let i = 0; i < (got ? 200 : 20); i++) {
    await wait();
    const chat = await read();
    if (!chat) continue;
    const mine = chat.flatMap((m, at) => (m.role === "user" && m.content.startsWith(text) ? [at] : []));
    if (mine.length <= asked) return null;
    got = chat;
    if (chat.slice(mine[mine.length - 1]! + 1).some((m) => m.role === "assistant" || (m.role as string) === "error")) break;
  }
  return got;
}
