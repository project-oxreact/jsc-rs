// SPDX-License-Identifier: BSD-3-Clause
// Execute one service and locale per process. Capture code units before
// serialization, including any unpaired surrogates in segment input.
function units(text) {
    const out = [];
    for (let i = 0; i < text.length; ++i) out.push(text.charCodeAt(i));
    return out;
}
function record(x) {
    if (typeof x === "string") return {u16:units(x)};
    if (Array.isArray(x)) return x.map(record);
    if (x !== null && typeof x === "object")
        return Object.keys(x).map(key=>[key,record(x[key])]);
    if (x === undefined) return {missing:true};
    return x;
}
function constructorTrace(name, tag) {
    const start = Date.UTC(2021,10,7,5,30,0,123), end = start + 3600000;
    const conf = {
        Locale:[{hourCycle:"h23",numberingSystem:"arab"},"numberingSystem","latn",
            f=>[f.toString(),f.baseName,f.hourCycle,f.numberingSystem]],
        DateTimeFormat:[{timeZone:"America/New_York",year:"numeric",month:"long",day:"numeric",
            hour:"2-digit",minute:"2-digit",timeZoneName:"short"},"timeZoneName","long",
            f=>[f.format(start),f.formatToParts(start),f.formatRange(start,end),f.formatRangeToParts(start,end)]],
        NumberFormat:[{numberingSystem:"mathbold",style:"unit",unit:"meter-per-second",
            maximumFractionDigits:2,unitDisplay:"long"},"maximumFractionDigits",1,
            f=>[f.format(-1234.567),f.formatToParts(12345678901234567891n),f.formatRangeToParts(-2,5)]],
        PluralRules:[{minimumFractionDigits:0,type:"cardinal"},"minimumFractionDigits",2,
            f=>[f.select(1),f.select(2.001),f.selectRange(1,3)]],
        RelativeTimeFormat:[{numeric:"auto",style:"long"},"numeric","always",
            f=>[f.format(-1,"day"),f.formatToParts(-12345.675,"month")]],
        Segmenter:[{granularity:"word"},"granularity","grapheme",f=>{
            const seg=f.segment("e\u0301👩🏾‍🚀🇩🇪\ud800! 中");
            return [Array.from(seg,s=>[s.segment,s.index,s.isWordLike]),seg.containing(4)];
        }],
        DisplayNames:[{type:"language",style:"long",fallback:"none"},"fallback","code",
            f=>[f.of("zh-Hant"),f.of("fr-CA"),f.of("zz-ZZ")]],
        DurationFormat:[{style:"digital",fractionalDigits:3},"fractionalDigits",1,f=>{
            const value={hours:-1,minutes:-4,seconds:-2,milliseconds:-936};
            return [f.format(value),f.formatToParts(value)];
        }],
        Collator:[{sensitivity:"variant",numeric:true},"numeric",false,
            f=>[f.compare("2","10"),f.compare("e\u0301","é"),f.compare("Ö","z")]],
        ListFormat:[{type:"conjunction",style:"long"},"type","disjunction",
            f=>[f.format(["a","b","c"]),f.formatToParts(["🌿","e\u0301","z"])]]
    };
    const [defaults, key, change, show] = conf[name];
    const C=Intl[name], sentinel={}, events=[];
    const locales=name==="Locale"?tag:{
        get length(){events.push("length");return 1},
        get 0(){events.push("locale");return tag}
    };
    let phase;
    const options=new Proxy(defaults,{
        get(obj,k){
            events.push("get "+String(k));
            if (k===key && phase==="throw") throw sentinel;
            const v=k===key && phase==="change"?change:obj[k];
            if(typeof v==="string") return {toString(){events.push("string "+k);return v}};
            if(typeof v==="number") return {valueOf(){events.push("number "+k);return v}};
            return v;
        }
    });
    let first, baseline;
    for(phase of ["cold","warm","throw","change","restore"]){
        events.length=0;
        let value;
        try {
            const f=new C(locales,options);
            if (phase==="throw" || f===first) throw new Error("invalid cache hit");
            const resolved=name==="Locale"?null:f.resolvedOptions();
            value=record([resolved,show(f)]);
            if(phase==="cold") first=f;
        }catch(e){
            if(e!==sentinel || phase!=="throw") throw e;
            value="sentinel";
        }
        if(!events.includes("get "+key))throw new Error("getter not observed");
        const data=JSON.stringify([events,value]);
        if(phase==="cold")baseline=data;
        if((phase==="warm" || phase==="restore") && data!==baseline)throw new Error("unstable read");
        if(phase==="change" && data===baseline)throw new Error("stale options");
        print(JSON.stringify([name,tag,phase,events,value]));
        fullGC();
    }
    const method=name==="Locale"?C.prototype.toString:C.prototype.resolvedOptions;
    try{method.call(Object.create(null));throw new Error("forged brand accepted")}
    catch(e){if(!(e instanceof TypeError))throw e;print(JSON.stringify([name,tag,"brand",e.name]))}
    print(JSON.stringify([name,tag,"retained",record(show(first))]));
}

// Verify that intrinsic callers still read the user's options at each call.
function callerTrace(tag) {
    const events=[];
    let phase;
    const options={get numberingSystem(){
        events.push("nu");
        if(phase==="throw") throw events;
        return phase==="change"?"arab":"mathbold";
    }};
    const date=new Date(1582999312789);
    const calls=[
        ["number",()=> (-1234.75).toLocaleString(tag,options)],
        ["bigint",()=> (12345678901234567891n).toLocaleString(tag,options)],
        ["array",()=> [1,2n].toLocaleString(tag,options)],
        ["typed",()=> new Uint32Array([12345,67]).toLocaleString(tag,options)],
        ["date",()=> date.toLocaleString(tag,options)],
        ["time",()=> date.toLocaleTimeString(tag,options)],
        ["duration",()=> Temporal.Duration.from({seconds:23}).toLocaleString(tag,options)]
    ];
    for(phase of ["cold","warm","throw","change","restore"]){
        for(const [name,call] of calls){
            events.length=0;
            let result;
            try{
                result=record(call());
                if(phase==="throw") throw new Error("missing abrupt completion");
            }catch(e){
                if(e!==events || phase!=="throw") throw e;
                result="sentinel";
            }
            if(!events.length)throw new Error("missed numberingSystem");
            print(JSON.stringify([name,tag,phase,events,result]));
        }
        fullGC();
    }
}
