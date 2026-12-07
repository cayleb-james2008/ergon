// Only a plain "about to do this" sentence is shown. The rest of a model's reasoning is it talking to itself.
const VERB = /^(?:check|look|read|find|search|compar|draft|writ|prepar|review|add|total|calculat|open|pull|updat|gather|creat|list|count|work|get|put|mak|summari[sz])(?:e|ing|ting|ling)?\b/i;
const FILLER = /^(?:(?:ok(?:ay)?|so|now|hmm|first|next|then|also|alright)[,:]?\s+)+/i;
const INTENT = /^(?:let me|let['’]s|i['’]ll|i will|i need to|i should|i can|i['’]m going to|we need to|we should|we['’]ll)\s+(?:(?:first|also|now|quickly|just|then)\s+)?/i;
const INNER = /\b(?:user|emit|tools?|calls?|card|done|json|assistant|system|sample|schema|prompt|instructions?)\b|reject|repeat|_|\w{2,}\d|\bexpected|summarycard|["{}]/i;

/** The latest sentence of a model's reasoning that says what it is about to do, as a short line (empty otherwise). */
export function thinkingLine(raw: string): string {
  const sentences = raw.replace(/\s+/g, " ").match(/.+?[.!?](?=\s|$)/g) ?? [];
  for (const sentence of sentences.reverse()) {
    const said = sentence.trim().replace(FILLER, "");
    const rest = said.replace(INTENT, "");
    // "Let me check …" or "Checking …": a bare "Check …" is an order the model is quoting to itself.
    const about = VERB.test(rest) && (rest !== said || /^\w+ing\b/i.test(rest));
    if (!about || said.length <= 12 || INNER.test(said)) continue;
    const line = rest.replace(/[`*#]/g, "");
    const out = line.charAt(0).toUpperCase() + line.slice(1);
    return out.length > 110 ? `${out.slice(0, 107)}…` : out;
  }
  return "";
}
