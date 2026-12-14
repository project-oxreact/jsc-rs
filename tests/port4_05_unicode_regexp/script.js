function t(label, f) { try { print(label, String(f())); } catch (e) { print(label, 'throws', e.constructor.name); } }
t('w ui', () => [/\w/ui.test('\u017f'), /\w/ui.test('\u212a'), /\W/ui.test('\u017f'), /[\w]/ui.test('\u017f'), /[^\w]/ui.test('\u017f'), /[\W]/ui.test('\u017f')]);
t('b ui', () => [/\b/ui.test('\u017f'), /\B/ui.test('\u017f'), /a\b/ui.test('a\u017f')]);
t('w vi', () => [/\w/vi.test('\u017f'), /\b/vi.test('\u212a'), /[\W]/vi.test('\u017f')]);
t('modifier w', () => [/(?i:\w)/u.test('\u017f'), /(?i:\W)/u.test('\u017f'), /(?-i:\w)/ui.test('\u017f')]);
t('modifier b', () => [/(?i:\b)/u.test('\u017f'), /(?i:Z\B)/u.test('Z\u017f'), /(?-i:\b)/ui.test('\u017f')]);
t('full fold', () => [/\u0390/ui.test('\u1fd3'), /\u{fb05}/ui.test('\ufb06'), /[\u0390]/ui.test('\u1fd3'), /\u1fe3/ui.test('\u03b0')]);
t('quantified assertion', () => { try { RegExp('.(?=.)?', 'u'); return 'no error'; } catch (e) { return e.name; } });
t('reverse fold', () => [/ΐ/ui.test('ΐ'), /[ΐ]/ui.test('ΐ'), /[ﬅ]/ui.test('ﬆ'), /(ΐ)\1/ui.test('ΐΐ')]);
t('controls no i', () => [/\W/u.test('ſ'), /[\W]/u.test('K'), /\b/u.test('ſ'), /ΐ/u.test('ΐ'), /\W/i.test('ſ'), /\b/i.test('K'), /[\W]/i.test('ſ'), /ΐ/i.test('ΐ')]);
t('controls other', () => [/İ/ui.test('i'), /ı/ui.test('I'), /s/ui.test('ſ'), /k/i.test('K'), /ß/ui.test('ẞ'), /[^\W]/ui.test('ſ'), /\W/vi.test('ſ'), /[\W]/ui.test('-'), /\W/ui.test('s')]);
t('quantify ok', () => [new RegExp('(?:(?=.))?', 'u').source, new RegExp('.(?=.)?').source, new RegExp('(?!a)*').source, new RegExp('((?=a))+', 'u').source]);
['(?=.)*', '(?!.){2}', '(?=.)+?'].forEach(p => ['u', 'v'].forEach(f => t('quantify ' + p + ' ' + f, () => new RegExp(p, f).source)));
