import { describe, expect, it } from 'vitest';
import { findTextRanges } from './findReplace';

describe('findTextRanges', () => {
  it('finds non-overlapping matches case-insensitively by default', () => {
    expect(findTextRanges('Alpha beta alpha', 'alpha')).toEqual([
      { index: 0, length: 5 },
      { index: 11, length: 5 }
    ]);
  });

  it('supports case-sensitive matching', () => {
    expect(findTextRanges('Alpha alpha', 'Alpha', true)).toEqual([{ index: 0, length: 5 }]);
  });

  it('keeps original UTF-16 offsets after lowercase expansion and surrogate pairs', () => {
    expect(findTextRanges('İ😀aİA', 'a')).toEqual([{ index: 3, length: 1 }, { index: 5, length: 1 }]);
    expect(findTextRanges('İ😀a', 'i\u0307😀')).toEqual([{ index: 0, length: 3 }]);
    expect(findTextRanges('İabc', 'i')).toEqual([]);
    expect(findTextRanges('😀', '\uDE00', true)).toEqual([]);
    expect(findTextRanges('ΑΘΗΝΑΣ', 'αθηνασ')).toEqual([{ index: 0, length: 6 }]);
  });

  it('returns no ranges for empty queries', () => {
    expect(findTextRanges('Draft', '')).toEqual([]);
  });
});
