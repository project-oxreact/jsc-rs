// An invalid literal is an early error of the script that holds it, so eval
// and Function report it before running any of their code.
var ran = 0;
var indirect = globalThis['ev' + 'al'];
var literals = [
    '/\\p{ASCII=F}/u', '/\\p{Nope}/u', '/\\P{}/u', '/\\p{Lu}/v; /(?<a>)(?<a>)/', '/a{2,1}/',
    '/(?<=a)+/u', '/\\c1/u', '/[b-a]/', '/\\k<x>/u', '/x{/u', '/(?z)/', '/[[a-z]&&-]/v',
    '/\\p{L}/u', '/[\\p{L}--[a]]/v', '/a{2,}/',
];
for (var index = 0; index < literals.length; index++) {
    var text = literals[index];
    for (var pair of [['eval', () => indirect('ran++; ' + text)], ['Function', () => Function('ran++; ' + text)()]]) {
        var how = pair[0], run = pair[1];
        ran = 0;
        try { run(); print(how, text, 'ok', ran); }
        catch (e) { print(how, text, e.constructor.name, e.message, ran); }
    }
}
for (var call of [function () { /a/(); }, function () { new /a/; }, function () { ({})(); }, function () { [1](2); }]) {
  try { call(); print('no'); } catch (e) { print(e.constructor.name, e.message); }
}
