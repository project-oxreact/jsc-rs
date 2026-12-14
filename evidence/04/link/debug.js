function pause(x) {
    let y = x + 2;
    try {
        debugger;
        return y;
    } catch (e) {
        return -1;
    }
}
print(pause(40));
