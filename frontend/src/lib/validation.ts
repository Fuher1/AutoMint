/**
 * Username validation to prevent invisible and lookalike characters (#1454).
 * 
 * Rules:
 * - Only allow alphanumeric characters (A-Z, a-z, 0-9), underscores, and hyphens
 * - Prevent zero-width spaces, invisible characters, and Unicode lookalikes
 * - Length between 3 and 20 characters
 * - Cannot start or end with underscore or hyphen
 */

export interface ValidationResult {
  valid: boolean;
  error?: string;
}

/**
 * Validates a username against security and usability rules.
 */
export function validateUsername(username: string): ValidationResult {
  // Check length
  if (username.length < 3) {
    return { valid: false, error: 'Username must be at least 3 characters long' };
  }
  if (username.length > 20) {
    return { valid: false, error: 'Username must be at most 20 characters long' };
  }

  // Check for invisible characters (zero-width, control characters, etc.)
  // Unicode categories: Cf (Format), Cc (Control), Zs (Space Separator excluding normal space), Zl (Line Separator), Zp (Paragraph Separator)
  const invisibleCharsRegex = /[\u0000-\u001F\u007F-\u009F\u00AD\u034F\u061C\u115F\u1160\u17B4\u17B5\u180B-\u180D\u200B-\u200F\u202A-\u202E\u2060-\u206F\u3164\uFEFF\uFFA0\uFFF0-\uFFFF]/;
  if (invisibleCharsRegex.test(username)) {
    return { valid: false, error: 'Username contains invisible or control characters' };
  }

  // Only allow basic alphanumeric, underscore, and hyphen (no Unicode lookalikes)
  const validCharsRegex = /^[a-zA-Z0-9_-]+$/;
  if (!validCharsRegex.test(username)) {
    return { valid: false, error: 'Username can only contain letters, numbers, underscores, and hyphens' };
  }

  // Cannot start or end with underscore or hyphen
  if (/^[_-]|[_-]$/.test(username)) {
    return { valid: false, error: 'Username cannot start or end with underscore or hyphen' };
  }

  // Check for excessive repetition (like "____" or "----")
  if (/([_-])\1{2,}/.test(username)) {
    return { valid: false, error: 'Username cannot contain more than 2 consecutive underscores or hyphens' };
  }

  return { valid: true };
}

/**
 * Sanitizes a username by removing invalid characters.
 * Useful for providing real-time feedback as users type.
 */
export function sanitizeUsername(input: string): string {
  // Remove all non-alphanumeric characters except underscore and hyphen
  let sanitized = input.replace(/[^a-zA-Z0-9_-]/g, '');
  
  // Limit length
  sanitized = sanitized.slice(0, 20);
  
  return sanitized;
}

/**
 * Checks if a string contains any lookalike characters that could be used for spoofing.
 * This is a stricter check than the basic validation.
 */
export function containsLookalikes(text: string): boolean {
  // Common Unicode lookalikes that could impersonate ASCII
  const lookalikePairs = [
    // Cyrillic lookalikes
    { char: 'а', looks_like: 'a' }, // Cyrillic a
    { char: 'е', looks_like: 'e' }, // Cyrillic e
    { char: 'о', looks_like: 'o' }, // Cyrillic o
    { char: 'р', looks_like: 'p' }, // Cyrillic r
    { char: 'с', looks_like: 'c' }, // Cyrillic s
    { char: 'у', looks_like: 'y' }, // Cyrillic y
    { char: 'х', looks_like: 'x' }, // Cyrillic x
    // Greek lookalikes
    { char: 'α', looks_like: 'a' },
    { char: 'ο', looks_like: 'o' },
    { char: 'ν', looks_like: 'v' },
    // Mathematical alphanumerics
    { char: '𝐀', looks_like: 'A' },
    { char: '𝐚', looks_like: 'a' },
  ];

  for (const pair of lookalikePairs) {
    if (text.includes(pair.char)) {
      return true;
    }
  }

  // Check for characters outside basic ASCII alphanumeric + underscore + hyphen
  return !/^[a-zA-Z0-9_-]*$/.test(text);
}
