const n = Temporal.Now;
print(n.timeZoneId(), n.instant().epochNanoseconds, n.instant() !== n.instant());
for (const tz of [undefined, 'UTC', 'America/New_York', 'Australia/Lord_Howe', '+05:45',
                  new Temporal.ZonedDateTime(0n, 'Pacific/Apia')]) {
    print(n.plainDateISO(tz).toString(), n.plainTimeISO(tz).toString(),
          n.plainDateTimeISO(tz).toString(), n.zonedDateTimeISO(tz).toString());
}
for (let tz of [null, {}, 5, "bad", "+25:00"]) {
    try { n.plainTimeISO(tz); } catch (e) { print(e.name, e.message); }
}
