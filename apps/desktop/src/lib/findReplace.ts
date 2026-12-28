export interface FindRange {
  index: number;
  length: number;
}

export function findTextRanges(text: string, query: string, caseSensitive = false): FindRange[] {
  if (query.length === 0) {
    return [];
  }

  const haystack = caseSensitive ? text : foldCase(text);
  const needle = caseSensitive ? query : foldCase(query);
  const boundaries = haystack.length === text.length ? undefined : foldedBoundaries(text);
  const ranges: FindRange[] = [];
  let offset = 0;

  while (offset <= haystack.length) {
    const index = haystack.indexOf(needle, offset);
    if (index === -1) {
      break;
    }
    const end = index + needle.length;
    const originalStart = boundaries ? boundaries[index] : index;
    const originalEnd = boundaries ? boundaries[end] : end;
    if (originalStart === undefined || originalEnd === undefined ||
        !isCharacterBoundary(text, originalStart) || !isCharacterBoundary(text, originalEnd)) {
      offset = index + 1;
      continue;
    }
    ranges.push({ index: originalStart, length: originalEnd - originalStart });
    offset = end;
  }

  return ranges;
}

function isCharacterBoundary(text: string, index: number): boolean {
  const before = text.charCodeAt(index - 1);
  const after = text.charCodeAt(index);
  return !(before >= 0xD800 && before <= 0xDBFF && after >= 0xDC00 && after <= 0xDFFF);
}

function foldCase(text: string): string {
  return text.toLowerCase().replaceAll('ς', 'σ');
}

function foldedBoundaries(text: string): Array<number | undefined> {
  // Default Unicode lowercase can expand a character, and the final-sigma rule preserves length.
  // Only accept matches whose endpoints correspond to original character boundaries.
  const boundaries = [0];
  let originalIndex = 0;
  let foldedIndex = 0;
  for (const character of text) {
    originalIndex += character.length;
    foldedIndex += character.toLowerCase().length;
    boundaries[foldedIndex] = originalIndex;
  }
  return boundaries;
}
