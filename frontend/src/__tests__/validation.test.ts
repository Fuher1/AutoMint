import { validateUsername, sanitizeUsername, containsLookalikes } from '@/lib/validation';

describe('Username Validation', () => {
  describe('validateUsername', () => {
    it('should accept valid usernames', () => {
      const validUsernames = [
        'john_doe',
        'alice123',
        'bob-smith',
        'user_name_123',
        'CoolUser99',
        'abc',
        'a1b2c3d4e5f6g7h8i9j0',
      ];

      validUsernames.forEach((username) => {
        const result = validateUsername(username);
        expect(result.valid).toBe(true);
        expect(result.error).toBeUndefined();
      });
    });

    it('should reject usernames that are too short', () => {
      const result = validateUsername('ab');
      expect(result.valid).toBe(false);
      expect(result.error).toContain('at least 3 characters');
    });

    it('should reject usernames that are too long', () => {
      const result = validateUsername('a'.repeat(21));
      expect(result.valid).toBe(false);
      expect(result.error).toContain('at most 20 characters');
    });

    it('should reject usernames with invisible characters', () => {
      const invisibleUsernames = [
        'user\u200Bname', // zero-width space
        'user\u200Cname', // zero-width non-joiner
        'user\u200Dname', // zero-width joiner
        'user\uFEFFname', // zero-width no-break space
        'user\u0000name', // null character
      ];

      invisibleUsernames.forEach((username) => {
        const result = validateUsername(username);
        expect(result.valid).toBe(false);
        expect(result.error).toContain('invisible');
      });
    });

    it('should reject usernames with special characters', () => {
      const specialCharUsernames = [
        'user@name',
        'user#name',
        'user$name',
        'user%name',
        'user name', // space
        'user.name',
        'user!name',
      ];

      specialCharUsernames.forEach((username) => {
        const result = validateUsername(username);
        expect(result.valid).toBe(false);
        expect(result.error).toContain('letters, numbers, underscores, and hyphens');
      });
    });

    it('should reject usernames starting with underscore or hyphen', () => {
      expect(validateUsername('_username').valid).toBe(false);
      expect(validateUsername('-username').valid).toBe(false);
    });

    it('should reject usernames ending with underscore or hyphen', () => {
      expect(validateUsername('username_').valid).toBe(false);
      expect(validateUsername('username-').valid).toBe(false);
    });

    it('should reject usernames with excessive repetition', () => {
      expect(validateUsername('user___name').valid).toBe(false);
      expect(validateUsername('user---name').valid).toBe(false);
    });

    it('should accept usernames with reasonable underscores and hyphens', () => {
      expect(validateUsername('user_name').valid).toBe(true);
      expect(validateUsername('user-name').valid).toBe(true);
      expect(validateUsername('user__name').valid).toBe(true); // 2 consecutive is ok
      expect(validateUsername('user--name').valid).toBe(true); // 2 consecutive is ok
    });
  });

  describe('sanitizeUsername', () => {
    it('should remove invalid characters', () => {
      expect(sanitizeUsername('user@name')).toBe('username');
      expect(sanitizeUsername('user name')).toBe('username');
      expect(sanitizeUsername('user#123')).toBe('user123');
    });

    it('should keep valid characters', () => {
      expect(sanitizeUsername('user_name-123')).toBe('user_name-123');
    });

    it('should limit length to 20 characters', () => {
      const long = 'a'.repeat(30);
      expect(sanitizeUsername(long)).toBe('a'.repeat(20));
    });

    it('should remove invisible characters', () => {
      expect(sanitizeUsername('user\u200Bname')).toBe('username');
    });
  });

  describe('containsLookalikes', () => {
    it('should detect Cyrillic lookalikes', () => {
      expect(containsLookalikes('аdmin')).toBe(true); // Cyrillic 'а'
      expect(containsLookalikes('admin')).toBe(false); // Latin 'a'
    });

    it('should detect Greek lookalikes', () => {
      expect(containsLookalikes('αlpha')).toBe(true); // Greek alpha
      expect(containsLookalikes('alpha')).toBe(false); // Latin
    });

    it('should accept pure ASCII', () => {
      expect(containsLookalikes('valid_user-123')).toBe(false);
    });

    it('should detect any non-ASCII characters', () => {
      expect(containsLookalikes('usér')).toBe(true); // é is not ASCII
      expect(containsLookalikes('用户')).toBe(true); // Chinese characters
    });
  });
});
