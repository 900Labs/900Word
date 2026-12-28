const allowedLinkProtocols = new Set(['http:', 'https:', 'mailto:']);

// Match word-core's text rules and reject lone UTF-16 surrogates, which Rust strings cannot contain.
const disallowedModelText = /[\u0000-\u0008\u000B\u000C\u000E-\u001F\u007F\uD800-\uDFFF\uFFFE\uFFFF]/gu;

export function sanitizeModelText(text: string): string {
  return text.replace(disallowedModelText, '');
}

export function disallowedModelTextMatches(text: string): Iterable<RegExpMatchArray> {
  return text.matchAll(disallowedModelText);
}

export function sanitizeEditorHref(href: string): string | undefined {
  const trimmed = href.trim();
  if (!trimmed) {
    return undefined;
  }

  if (trimmed.startsWith('#')) {
    const fragment = sanitizeBookmarkId(trimmed.slice(1));
    return fragment ? `#${fragment}` : undefined;
  }

  try {
    const url = new URL(trimmed);
    return allowedLinkProtocols.has(url.protocol) ? trimmed : undefined;
  } catch {
    return undefined;
  }
}

export function sanitizeBookmarkId(value: string): string | undefined {
  const trimmed = value.trim();
  if (!/^[A-Za-z][A-Za-z0-9_-]{0,63}$/.test(trimmed)) {
    return undefined;
  }
  return trimmed;
}
