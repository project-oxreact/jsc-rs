// SPDX-License-Identifier: BSD-3-Clause
// Use epoch milliseconds independent of the host zone and local Date parsing.
for (const [timeZone, transition] of [
    ["uS/eAsTeRn", 1615705200000], ["America/New_York", 1636264800000],
    ["Australia/Lord_Howe", 1601739000000], ["Australia/Lord_Howe", 1617462000000],
    ["Pacific/Apia", 1325239200000], ["Europe/Paris", -1855958961000],
    ["Asia/Calcutta", 0], ["Europe/Kiev", 0], ["Etc/GMT+5", 0], ["GMT", 0]
]) {
    const f = new Intl.DateTimeFormat("en-GB", {
        timeZone, year:"numeric", month:"2-digit", day:"2-digit",
        hour:"2-digit", minute:"2-digit", second:"2-digit",
        fractionalSecondDigits:3, timeZoneName:"longOffset"
    });
    print(f.resolvedOptions().timeZone, f.format(transition-1), f.format(transition));
}
for (const zone of ["PST","Etc/Unknown","GMT+2","Mars/Olympus","America/New_York\0"]) {
    try { new Intl.DateTimeFormat("en-US", {timeZone:zone}); print("accepted"); }
    catch (e) { print(e.name); }
}
