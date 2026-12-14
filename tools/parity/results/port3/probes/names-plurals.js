const names = (locale, code) => new Intl.DisplayNames(locale, { type: "language" }).of(code);
const select = (locale, n, options) => new Intl.PluralRules(locale, options).select(n);
print("1 compound with its own name:", names("en", "ar-001"), "|", names("de", "hi-Latn"));
print("2 alias:", names("en", "cmn-Hans"));
print("3 exponent below zero:", select("fr", 0.1, { notation: "scientific" }), select("es", 0.5, { notation: "scientific" }));
print("4 1e21:", select("fr", 1e21), select("es", 1e21), select("hi", 1e21), select("he", 1e21, { minimumFractionDigits: 1 }));
print("5 locale coverage:", new Intl.PluralRules("cs").resolvedOptions().locale, select("cs", 2), select("lt", 21), select("fil", 4));
print("6 name coverage:", names("en", "ro-MD"), "|", names("en", "de-1901"), "|", names("it", "fr-BE"));
