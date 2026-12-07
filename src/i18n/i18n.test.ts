import { describe, expect, it } from 'vitest';
import { catalogsForTest, translate } from './index';

describe('i18n', () => {
  it('de and en have identical keys', () => {
    expect(Object.keys(catalogsForTest.en).sort()).toEqual(Object.keys(catalogsForTest.de).sort());
  });

  it('substitutes parameters', () => {
    expect(translate('de', 'about.version', { version: '1.2.3' })).toBe('Version 1.2.3');
  });

  it('leaves unknown placeholders untouched', () => {
    expect(translate('en', 'about.version')).toBe('Version {version}');
  });
});
