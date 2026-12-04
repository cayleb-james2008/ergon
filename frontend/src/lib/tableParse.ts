export type DelimitedInspection = {
  rows: string[][];
  unclosedQuote: boolean;
  hasNullByte: boolean;
  raggedRows: number;
  maxCols: number;
  error: string | null;
};

/** Parse delimited text and surface structural issues (unclosed quotes, NUL bytes, or ragged extra columns). */
export function inspectDelimited(text: string, delimiter = ","): DelimitedInspection {
  const hasNullByte = text.includes("\0");
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = "";
  let inQuotes = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (inQuotes) {
      if (ch === '"') {
        if (text[i + 1] === '"') {
          cell += '"';
          i++;
        } else {
          inQuotes = false;
        }
      } else {
        cell += ch;
      }
    } else if (ch === '"') {
      inQuotes = true;
    } else if (ch === delimiter) {
      row.push(cell);
      cell = "";
    } else if (ch === "\r") {
      if (text[i + 1] === "\n") i++;
      row.push(cell);
      if (row.some((c) => c.length > 0)) rows.push(row);
      row = [];
      cell = "";
    } else if (ch === "\n") {
      row.push(cell);
      if (row.some((c) => c.length > 0)) rows.push(row);
      row = [];
      cell = "";
    } else {
      cell += ch;
    }
  }
  row.push(cell);
  if (row.some((c) => c.length > 0)) rows.push(row);

  const headerLen = rows.length > 0 ? rows[0].length : 0;
  let maxCols = headerLen;
  let raggedRows = 0;
  for (let r = 1; r < rows.length; r++) {
    const len = rows[r].length;
    if (len > maxCols) maxCols = len;
    if (len > headerLen) raggedRows += 1;
  }

  let error: string | null = null;
  if (hasNullByte) {
    error = "This file contains binary NUL bytes and cannot be safely edited in the spreadsheet grid.";
  } else if (inQuotes) {
    error = "Unclosed quotation mark detected in delimited data. Switch to raw text to repair quotes before saving.";
  } else if (raggedRows > 0) {
    error = `${raggedRows} ${raggedRows === 1 ? "row has" : "rows have"} more columns than the header (${headerLen} header cols vs up to ${maxCols} data cols). Grid edits are paused to prevent dropping columns.`;
  }

  return { rows, unclosedQuote: inQuotes, hasNullByte, raggedRows, maxCols, error };
}

export function parseDelimited(text: string, delimiter = ","): string[][] {
  return inspectDelimited(text, delimiter).rows;
}

export function parseCsv(text: string): string[][] {
  return parseDelimited(text, ",");
}
