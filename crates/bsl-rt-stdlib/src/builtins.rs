//! Unified builtin identifiers and dispatch metadata.
//!
//! Generated from the runtime dispatcher tables: every lowercase builtin
//! name (including English aliases) maps to one `BuiltinId`, which knows its
//! owning module and canonical spelling. This replaces the sequential scan
//! across module dispatchers on every builtin call.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinKind {
    Core,
    Bitwise,
    Strings,
    Math,
    Json,
    Streams,
    Regex,
}

#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinId {
    Pobitovoei,
    Pobitovoeine,
    Pobitovoeili,
    Pobitovoeisklyuchitelnoeili,
    Pobitovyysdvigvlevo,
    Pobitovyysdvigvpravo,
    Ustanovitbit,
    Proveritbit,
    Proveritpobitovoymaske,
    Strnachinaetsyas,
    Strzakanchivaetsyana,
    Strrazdelit,
    Strshablon,
    Strsoedinit,
    Strnayti,
    Strchislovhozhdeniy,
    Strchislostrok,
    Strpoluchitstroku,
    Sred,
    Lev,
    Prav,
    Simvol,
    Strzamenit,
    Nstr,
    Vreg,
    Nreg,
    Treg,
    Strsravnit,
    Okr,
    Log,
    Log10,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Exp,
    Pow,
    Min,
    Maks,
    Prochitatjson,
    Zapisatjson,
    Prochitatdatujson,
    Zapisatdatujson,
    Base64stroka,
    Base64znachenie,
    Poluchitdvoichnyedannyeizstroki,
    Poluchitstrokuizdvoichnyhdannyh,
    Tip,
    Tipznch,
    Stroka,
    Chislo,
    Strdlina,
    Soobschit,
    Zagruzitstsenariyizstroki,
    Opisanieoshibki,
    Informatsiyaoboshibke,
    Zapolnitznacheniyasvoystv,
    Obedinitputi,
    Podrobnoepredstavlenieoshibki,
    Kratkoepredstavlenieoshibki,
    Sokrlp,
    Kodsimvola,
    Format,
    Tekuschayadata,
    Tekuschayauniversalnayadata,
    Mestnoevremya,
    Universalnoevremya,
    God,
    Mesyats,
    Den,
    Chas,
    Minuta,
    Sekunda,
    Tsel,
    Xmlstroka,
    Xmlznachenie,
    Kodirovatstroku,
    Raskodirovatstroku,
    Data,
    Tekuschiykatalog,
    Ustanovittekuschiykatalog,
    Katalogprogrammy,
    Poluchitrazdelitelputi,
    Etofayl,
    Etokatalog,
    Tekuschayauniversalnayadatavmillisekundah,
    Pustayastroka,
    Poluchitimyavremennogofayla,
    Udalitfayly,
    Katalogvremennyhfaylov,
    Sozdatkatalog,
    Naytifayly,
    Poluchitmaskuvsefayly,
    Kopirovatfayl,
    Peremestitfayl,
    Poluchitperemennuyusredy,
    Znacheniezapolneno,
    Priostanovit,
    Osvoboditobekt,
    Vyipolnitsborkumusora,
    Podklyuchitvneshnyuyukomponentu,
    Strpodobnaporegulyarnomuvyrazheniyu,
    Strnaytiporegulyarnomuvyrazheniyu,
    Strnaytivseporegulyarnomuvyrazheniyu,
    Strzamenitporegulyarnomuvyrazheniyu,
    Poluchitbuferdvoichnyhdanxizstroki,
    Poluchitstrokuizbuferdvoichnyhdanx,
    Poluchitdvoichnyedannyeizbuferadvoichnyhdanx,
    Poluchitbuferdvoichnyhdanxizdvoichnyhdanx,
    Poluchithexstrokuizdvoichnyhdanx,
    Poluchithexstrokuizbuferadvoichnyhdanx,
    Poluchitdvoichnyedannyeizhexstroki,
    Poluchitbuferdvoichnyhdanxizhexstroki,
    Poluchitbuferdvoichnyhdanxizhexbuferadvoichnyhdanx,
    Poluchitdvoichnyedannyeizhexdvoichnyhdanx,
    Poluchithexbuferdvoichnyhdanxizbuferadvoichnyhdanx,
    Poluchithexdvoichnyedannyeizdvoichnyhdanx,
    Poluchitbase64strokuizdvoichnyhdanx,
    Poluchitbase64strokuizbuferadvoichnyhdanx,
    Poluchitdvoichnyedannyeizbase64stroki,
    Poluchitbuferdvoichnyhdanxizbase64stroki,
    Poluchitdvoichnyedannyeizbase64dvoichnyhdanx,
    Poluchitbase64buferdvoichnyhdanxizbuferadvoichnyhdanx,
    Poluchitbuferdvoichnyhdanxizbase64buferadvoichnyhdanx,
    Poluchitbase64dvoichnyedannyeizdvoichnyhdanx,
    Soedinitdvoichnyedannye,
    Razdelitdvoichnyedannye,
    Sokrp,
    Peremennyesredy,
    Ustanovitperemennuyusredy,
    Zavershitrabotu,
    Sozdatprotsess,
    Zapustitprilozhenie,
    Tekuschiiprotes,
    Naytiprotsessypoimeni,
    Naytiprotsesspoidientifikatoru,
    Nachalonedeli,
    Konetsnedeli,
    Chasovoypoyas,
    Poluchitdopustimyechasovyepoyasa,
    Predstavleniechasovogopoyasa,
    Smescheniestandartnogovremeni,
    Vyizvatssobytie,
}

impl BuiltinId {
    pub const ALL: &'static [BuiltinId] = &[
        BuiltinId::Pobitovoei,
        BuiltinId::Pobitovoeine,
        BuiltinId::Pobitovoeili,
        BuiltinId::Pobitovoeisklyuchitelnoeili,
        BuiltinId::Pobitovyysdvigvlevo,
        BuiltinId::Pobitovyysdvigvpravo,
        BuiltinId::Ustanovitbit,
        BuiltinId::Proveritbit,
        BuiltinId::Proveritpobitovoymaske,
        BuiltinId::Strnachinaetsyas,
        BuiltinId::Strzakanchivaetsyana,
        BuiltinId::Strrazdelit,
        BuiltinId::Strshablon,
        BuiltinId::Strsoedinit,
        BuiltinId::Strnayti,
        BuiltinId::Strchislovhozhdeniy,
        BuiltinId::Strchislostrok,
        BuiltinId::Strpoluchitstroku,
        BuiltinId::Sred,
        BuiltinId::Lev,
        BuiltinId::Prav,
        BuiltinId::Simvol,
        BuiltinId::Strzamenit,
        BuiltinId::Nstr,
        BuiltinId::Vreg,
        BuiltinId::Nreg,
        BuiltinId::Treg,
        BuiltinId::Strsravnit,
        BuiltinId::Okr,
        BuiltinId::Log,
        BuiltinId::Log10,
        BuiltinId::Sin,
        BuiltinId::Cos,
        BuiltinId::Tan,
        BuiltinId::Asin,
        BuiltinId::Acos,
        BuiltinId::Atan,
        BuiltinId::Exp,
        BuiltinId::Pow,
        BuiltinId::Min,
        BuiltinId::Maks,
        BuiltinId::Prochitatjson,
        BuiltinId::Zapisatjson,
        BuiltinId::Prochitatdatujson,
        BuiltinId::Zapisatdatujson,
        BuiltinId::Base64stroka,
        BuiltinId::Base64znachenie,
        BuiltinId::Poluchitdvoichnyedannyeizstroki,
        BuiltinId::Poluchitstrokuizdvoichnyhdannyh,
        BuiltinId::Tip,
        BuiltinId::Tipznch,
        BuiltinId::Stroka,
        BuiltinId::Chislo,
        BuiltinId::Strdlina,
        BuiltinId::Soobschit,
        BuiltinId::Zagruzitstsenariyizstroki,
        BuiltinId::Opisanieoshibki,
        BuiltinId::Informatsiyaoboshibke,
        BuiltinId::Zapolnitznacheniyasvoystv,
        BuiltinId::Obedinitputi,
        BuiltinId::Podrobnoepredstavlenieoshibki,
        BuiltinId::Kratkoepredstavlenieoshibki,
        BuiltinId::Sokrlp,
        BuiltinId::Kodsimvola,
        BuiltinId::Format,
        BuiltinId::Tekuschayadata,
        BuiltinId::Tekuschayauniversalnayadata,
        BuiltinId::Mestnoevremya,
        BuiltinId::Universalnoevremya,
        BuiltinId::God,
        BuiltinId::Mesyats,
        BuiltinId::Den,
        BuiltinId::Chas,
        BuiltinId::Minuta,
        BuiltinId::Sekunda,
        BuiltinId::Tsel,
        BuiltinId::Xmlstroka,
        BuiltinId::Xmlznachenie,
        BuiltinId::Kodirovatstroku,
        BuiltinId::Raskodirovatstroku,
        BuiltinId::Data,
        BuiltinId::Tekuschiykatalog,
        BuiltinId::Ustanovittekuschiykatalog,
        BuiltinId::Katalogprogrammy,
        BuiltinId::Poluchitrazdelitelputi,
        BuiltinId::Etofayl,
        BuiltinId::Etokatalog,
        BuiltinId::Tekuschayauniversalnayadatavmillisekundah,
        BuiltinId::Pustayastroka,
        BuiltinId::Poluchitimyavremennogofayla,
        BuiltinId::Udalitfayly,
        BuiltinId::Katalogvremennyhfaylov,
        BuiltinId::Sozdatkatalog,
        BuiltinId::Naytifayly,
        BuiltinId::Poluchitmaskuvsefayly,
        BuiltinId::Kopirovatfayl,
        BuiltinId::Peremestitfayl,
        BuiltinId::Poluchitperemennuyusredy,
        BuiltinId::Znacheniezapolneno,
        BuiltinId::Priostanovit,
        BuiltinId::Osvoboditobekt,
        BuiltinId::Vyipolnitsborkumusora,
        BuiltinId::Podklyuchitvneshnyuyukomponentu,
        BuiltinId::Strpodobnaporegulyarnomuvyrazheniyu,
        BuiltinId::Strnaytiporegulyarnomuvyrazheniyu,
        BuiltinId::Strnaytivseporegulyarnomuvyrazheniyu,
        BuiltinId::Strzamenitporegulyarnomuvyrazheniyu,
        BuiltinId::Poluchitbuferdvoichnyhdanxizstroki,
        BuiltinId::Poluchitstrokuizbuferdvoichnyhdanx,
        BuiltinId::Poluchitdvoichnyedannyeizbuferadvoichnyhdanx,
        BuiltinId::Poluchitbuferdvoichnyhdanxizdvoichnyhdanx,
        BuiltinId::Poluchithexstrokuizdvoichnyhdanx,
        BuiltinId::Poluchithexstrokuizbuferadvoichnyhdanx,
        BuiltinId::Poluchitdvoichnyedannyeizhexstroki,
        BuiltinId::Poluchitbuferdvoichnyhdanxizhexstroki,
        BuiltinId::Poluchitbuferdvoichnyhdanxizhexbuferadvoichnyhdanx,
        BuiltinId::Poluchitdvoichnyedannyeizhexdvoichnyhdanx,
        BuiltinId::Poluchithexbuferdvoichnyhdanxizbuferadvoichnyhdanx,
        BuiltinId::Poluchithexdvoichnyedannyeizdvoichnyhdanx,
        BuiltinId::Poluchitbase64strokuizdvoichnyhdanx,
        BuiltinId::Poluchitbase64strokuizbuferadvoichnyhdanx,
        BuiltinId::Poluchitdvoichnyedannyeizbase64stroki,
        BuiltinId::Poluchitbuferdvoichnyhdanxizbase64stroki,
        BuiltinId::Poluchitdvoichnyedannyeizbase64dvoichnyhdanx,
        BuiltinId::Poluchitbase64buferdvoichnyhdanxizbuferadvoichnyhdanx,
        BuiltinId::Poluchitbuferdvoichnyhdanxizbase64buferadvoichnyhdanx,
        BuiltinId::Poluchitbase64dvoichnyedannyeizdvoichnyhdanx,
        BuiltinId::Soedinitdvoichnyedannye,
        BuiltinId::Razdelitdvoichnyedannye,
        BuiltinId::Sokrp,
        BuiltinId::Peremennyesredy,
        BuiltinId::Ustanovitperemennuyusredy,
        BuiltinId::Zavershitrabotu,
        BuiltinId::Sozdatprotsess,
        BuiltinId::Zapustitprilozhenie,
        BuiltinId::Tekuschiiprotes,
        BuiltinId::Naytiprotsessypoimeni,
        BuiltinId::Naytiprotsesspoidientifikatoru,
        BuiltinId::Nachalonedeli,
        BuiltinId::Konetsnedeli,
        BuiltinId::Chasovoypoyas,
        BuiltinId::Poluchitdopustimyechasovyepoyasa,
        BuiltinId::Predstavleniechasovogopoyasa,
        BuiltinId::Smescheniestandartnogovremeni,
        BuiltinId::Vyizvatssobytie,
    ];

    pub const fn kind(self) -> BuiltinKind {
        match self {
            BuiltinId::Pobitovoei => BuiltinKind::Bitwise,
            BuiltinId::Pobitovoeine => BuiltinKind::Bitwise,
            BuiltinId::Pobitovoeili => BuiltinKind::Bitwise,
            BuiltinId::Pobitovoeisklyuchitelnoeili => BuiltinKind::Bitwise,
            BuiltinId::Pobitovyysdvigvlevo => BuiltinKind::Bitwise,
            BuiltinId::Pobitovyysdvigvpravo => BuiltinKind::Bitwise,
            BuiltinId::Ustanovitbit => BuiltinKind::Bitwise,
            BuiltinId::Proveritbit => BuiltinKind::Bitwise,
            BuiltinId::Proveritpobitovoymaske => BuiltinKind::Bitwise,
            BuiltinId::Strnachinaetsyas => BuiltinKind::Strings,
            BuiltinId::Strzakanchivaetsyana => BuiltinKind::Strings,
            BuiltinId::Strrazdelit => BuiltinKind::Strings,
            BuiltinId::Strshablon => BuiltinKind::Strings,
            BuiltinId::Strsoedinit => BuiltinKind::Strings,
            BuiltinId::Strnayti => BuiltinKind::Strings,
            BuiltinId::Strchislovhozhdeniy => BuiltinKind::Strings,
            BuiltinId::Strchislostrok => BuiltinKind::Strings,
            BuiltinId::Strpoluchitstroku => BuiltinKind::Strings,
            BuiltinId::Sred => BuiltinKind::Strings,
            BuiltinId::Lev => BuiltinKind::Strings,
            BuiltinId::Prav => BuiltinKind::Strings,
            BuiltinId::Simvol => BuiltinKind::Strings,
            BuiltinId::Strzamenit => BuiltinKind::Strings,
            BuiltinId::Nstr => BuiltinKind::Strings,
            BuiltinId::Vreg => BuiltinKind::Strings,
            BuiltinId::Nreg => BuiltinKind::Strings,
            BuiltinId::Treg => BuiltinKind::Strings,
            BuiltinId::Strsravnit => BuiltinKind::Strings,
            BuiltinId::Okr => BuiltinKind::Math,
            BuiltinId::Log => BuiltinKind::Math,
            BuiltinId::Log10 => BuiltinKind::Math,
            BuiltinId::Sin => BuiltinKind::Math,
            BuiltinId::Cos => BuiltinKind::Math,
            BuiltinId::Tan => BuiltinKind::Math,
            BuiltinId::Asin => BuiltinKind::Math,
            BuiltinId::Acos => BuiltinKind::Math,
            BuiltinId::Atan => BuiltinKind::Math,
            BuiltinId::Exp => BuiltinKind::Math,
            BuiltinId::Pow => BuiltinKind::Math,
            BuiltinId::Min => BuiltinKind::Math,
            BuiltinId::Maks => BuiltinKind::Math,
            BuiltinId::Prochitatjson => BuiltinKind::Json,
            BuiltinId::Zapisatjson => BuiltinKind::Json,
            BuiltinId::Prochitatdatujson => BuiltinKind::Json,
            BuiltinId::Zapisatdatujson => BuiltinKind::Json,
            BuiltinId::Base64stroka => BuiltinKind::Streams,
            BuiltinId::Base64znachenie => BuiltinKind::Streams,
            BuiltinId::Poluchitdvoichnyedannyeizstroki => BuiltinKind::Streams,
            BuiltinId::Poluchitstrokuizdvoichnyhdannyh => BuiltinKind::Streams,
            BuiltinId::Tip => BuiltinKind::Core,
            BuiltinId::Tipznch => BuiltinKind::Core,
            BuiltinId::Stroka => BuiltinKind::Core,
            BuiltinId::Chislo => BuiltinKind::Core,
            BuiltinId::Strdlina => BuiltinKind::Core,
            BuiltinId::Soobschit => BuiltinKind::Core,
            BuiltinId::Zagruzitstsenariyizstroki => BuiltinKind::Core,
            BuiltinId::Opisanieoshibki => BuiltinKind::Core,
            BuiltinId::Informatsiyaoboshibke => BuiltinKind::Core,
            BuiltinId::Zapolnitznacheniyasvoystv => BuiltinKind::Core,
            BuiltinId::Obedinitputi => BuiltinKind::Core,
            BuiltinId::Podrobnoepredstavlenieoshibki => BuiltinKind::Core,
            BuiltinId::Kratkoepredstavlenieoshibki => BuiltinKind::Core,
            BuiltinId::Sokrlp => BuiltinKind::Core,
            BuiltinId::Kodsimvola => BuiltinKind::Core,
            BuiltinId::Format => BuiltinKind::Core,
            BuiltinId::Tekuschayadata => BuiltinKind::Core,
            BuiltinId::Tekuschayauniversalnayadata => BuiltinKind::Core,
            BuiltinId::Mestnoevremya => BuiltinKind::Core,
            BuiltinId::Universalnoevremya => BuiltinKind::Core,
            BuiltinId::God => BuiltinKind::Core,
            BuiltinId::Mesyats => BuiltinKind::Core,
            BuiltinId::Den => BuiltinKind::Core,
            BuiltinId::Chas => BuiltinKind::Core,
            BuiltinId::Minuta => BuiltinKind::Core,
            BuiltinId::Sekunda => BuiltinKind::Core,
            BuiltinId::Tsel => BuiltinKind::Core,
            BuiltinId::Xmlstroka => BuiltinKind::Core,
            BuiltinId::Xmlznachenie => BuiltinKind::Core,
            BuiltinId::Kodirovatstroku => BuiltinKind::Core,
            BuiltinId::Raskodirovatstroku => BuiltinKind::Core,
            BuiltinId::Data => BuiltinKind::Core,
            BuiltinId::Tekuschiykatalog => BuiltinKind::Core,
            BuiltinId::Ustanovittekuschiykatalog => BuiltinKind::Core,
            BuiltinId::Katalogprogrammy => BuiltinKind::Core,
            BuiltinId::Poluchitrazdelitelputi => BuiltinKind::Core,
            BuiltinId::Etofayl => BuiltinKind::Core,
            BuiltinId::Etokatalog => BuiltinKind::Core,
            BuiltinId::Tekuschayauniversalnayadatavmillisekundah => BuiltinKind::Core,
            BuiltinId::Pustayastroka => BuiltinKind::Core,
            BuiltinId::Poluchitimyavremennogofayla => BuiltinKind::Core,
            BuiltinId::Udalitfayly => BuiltinKind::Core,
            BuiltinId::Katalogvremennyhfaylov => BuiltinKind::Core,
            BuiltinId::Sozdatkatalog => BuiltinKind::Core,
            BuiltinId::Naytifayly => BuiltinKind::Core,
            BuiltinId::Poluchitmaskuvsefayly => BuiltinKind::Core,
            BuiltinId::Kopirovatfayl => BuiltinKind::Core,
            BuiltinId::Peremestitfayl => BuiltinKind::Core,
            BuiltinId::Poluchitperemennuyusredy => BuiltinKind::Core,
            BuiltinId::Znacheniezapolneno => BuiltinKind::Core,
            BuiltinId::Priostanovit => BuiltinKind::Core,
            BuiltinId::Osvoboditobekt => BuiltinKind::Core,
            BuiltinId::Vyipolnitsborkumusora => BuiltinKind::Core,
            BuiltinId::Podklyuchitvneshnyuyukomponentu => BuiltinKind::Core,
            BuiltinId::Strpodobnaporegulyarnomuvyrazheniyu
            | BuiltinId::Strnaytiporegulyarnomuvyrazheniyu
            | BuiltinId::Strnaytivseporegulyarnomuvyrazheniyu
            | BuiltinId::Strzamenitporegulyarnomuvyrazheniyu => BuiltinKind::Regex,
            BuiltinId::Poluchitbuferdvoichnyhdanxizstroki => BuiltinKind::Streams,
            BuiltinId::Poluchitstrokuizbuferdvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchitdvoichnyedannyeizbuferadvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchitbuferdvoichnyhdanxizdvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchithexstrokuizdvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchithexstrokuizbuferadvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchitdvoichnyedannyeizhexstroki => BuiltinKind::Streams,
            BuiltinId::Poluchitbuferdvoichnyhdanxizhexstroki => BuiltinKind::Streams,
            BuiltinId::Poluchitbuferdvoichnyhdanxizhexbuferadvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchitdvoichnyedannyeizhexdvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchithexbuferdvoichnyhdanxizbuferadvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchithexdvoichnyedannyeizdvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchitbase64strokuizdvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchitbase64strokuizbuferadvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchitdvoichnyedannyeizbase64stroki => BuiltinKind::Streams,
            BuiltinId::Poluchitbuferdvoichnyhdanxizbase64stroki => BuiltinKind::Streams,
            BuiltinId::Poluchitdvoichnyedannyeizbase64dvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Poluchitbase64buferdvoichnyhdanxizbuferadvoichnyhdanx => {
                BuiltinKind::Streams
            }
            BuiltinId::Poluchitbuferdvoichnyhdanxizbase64buferadvoichnyhdanx => {
                BuiltinKind::Streams
            }
            BuiltinId::Poluchitbase64dvoichnyedannyeizdvoichnyhdanx => BuiltinKind::Streams,
            BuiltinId::Soedinitdvoichnyedannye => BuiltinKind::Streams,
            BuiltinId::Razdelitdvoichnyedannye => BuiltinKind::Streams,
            BuiltinId::Sokrp => BuiltinKind::Core,
            BuiltinId::Peremennyesredy => BuiltinKind::Core,
            BuiltinId::Ustanovitperemennuyusredy => BuiltinKind::Core,
            BuiltinId::Zavershitrabotu => BuiltinKind::Core,
            BuiltinId::Sozdatprotsess => BuiltinKind::Core,
            BuiltinId::Zapustitprilozhenie => BuiltinKind::Core,
            BuiltinId::Tekuschiiprotes => BuiltinKind::Core,
            BuiltinId::Naytiprotsessypoimeni => BuiltinKind::Core,
            BuiltinId::Naytiprotsesspoidientifikatoru => BuiltinKind::Core,
            BuiltinId::Nachalonedeli => BuiltinKind::Core,
            BuiltinId::Konetsnedeli => BuiltinKind::Core,
            BuiltinId::Chasovoypoyas => BuiltinKind::Core,
            BuiltinId::Poluchitdopustimyechasovyepoyasa => BuiltinKind::Core,
            BuiltinId::Predstavleniechasovogopoyasa => BuiltinKind::Core,
            BuiltinId::Smescheniestandartnogovremeni => BuiltinKind::Core,
            BuiltinId::Vyizvatssobytie => BuiltinKind::Core,
        }
    }

    pub const fn canonical(self) -> &'static str {
        match self {
            BuiltinId::Pobitovoei => "побитовоеи",
            BuiltinId::Pobitovoeine => "побитовоеине",
            BuiltinId::Pobitovoeili => "побитовоеили",
            BuiltinId::Pobitovoeisklyuchitelnoeili => "побитовоеисключительноеили",
            BuiltinId::Pobitovyysdvigvlevo => "побитовыйсдвигвлево",
            BuiltinId::Pobitovyysdvigvpravo => "побитовыйсдвигвправо",
            BuiltinId::Ustanovitbit => "установитьбит",
            BuiltinId::Proveritbit => "проверитьбит",
            BuiltinId::Proveritpobitovoymaske => "проверитьпобитовоймаске",
            BuiltinId::Strnachinaetsyas => "стрначинаетсяс",
            BuiltinId::Strzakanchivaetsyana => "стрзаканчиваетсяна",
            BuiltinId::Strrazdelit => "стрразделить",
            BuiltinId::Strshablon => "стршаблон",
            BuiltinId::Strsoedinit => "стрсоединить",
            BuiltinId::Strnayti => "стрнайти",
            BuiltinId::Strchislovhozhdeniy => "стрчисловхождений",
            BuiltinId::Strchislostrok => "стрчислострок",
            BuiltinId::Strpoluchitstroku => "стрполучитьстроку",
            BuiltinId::Sred => "сред",
            BuiltinId::Lev => "лев",
            BuiltinId::Prav => "прав",
            BuiltinId::Simvol => "символ",
            BuiltinId::Strzamenit => "стрзаменить",
            BuiltinId::Nstr => "нстр",
            BuiltinId::Vreg => "врег",
            BuiltinId::Nreg => "нрег",
            BuiltinId::Treg => "трег",
            BuiltinId::Strsravnit => "стрсравнить",
            BuiltinId::Okr => "окр",
            BuiltinId::Log => "log",
            BuiltinId::Log10 => "log10",
            BuiltinId::Sin => "sin",
            BuiltinId::Cos => "cos",
            BuiltinId::Tan => "tan",
            BuiltinId::Asin => "asin",
            BuiltinId::Acos => "acos",
            BuiltinId::Atan => "atan",
            BuiltinId::Exp => "exp",
            BuiltinId::Pow => "pow",
            BuiltinId::Min => "мин",
            BuiltinId::Maks => "макс",
            BuiltinId::Prochitatjson => "прочитатьjson",
            BuiltinId::Zapisatjson => "записатьjson",
            BuiltinId::Prochitatdatujson => "прочитатьдатуjson",
            BuiltinId::Zapisatdatujson => "записатьдатуjson",
            BuiltinId::Base64stroka => "base64строка",
            BuiltinId::Base64znachenie => "base64значение",
            BuiltinId::Poluchitdvoichnyedannyeizstroki => "получитьдвоичныеданныеизстроки",
            BuiltinId::Poluchitstrokuizdvoichnyhdannyh => "получитьстрокуиздвоичныхданных",
            BuiltinId::Tip => "тип",
            BuiltinId::Tipznch => "типзнч",
            BuiltinId::Stroka => "строка",
            BuiltinId::Chislo => "число",
            BuiltinId::Strdlina => "стрдлина",
            BuiltinId::Soobschit => "сообщить",
            BuiltinId::Zagruzitstsenariyizstroki => "загрузитьсценарийизстроки",
            BuiltinId::Opisanieoshibki => "описаниеошибки",
            BuiltinId::Informatsiyaoboshibke => "информацияобошибке",
            BuiltinId::Zapolnitznacheniyasvoystv => "заполнитьзначениясвойств",
            BuiltinId::Obedinitputi => "объединитьпути",
            BuiltinId::Podrobnoepredstavlenieoshibki => "подробноепредставлениеошибки",
            BuiltinId::Kratkoepredstavlenieoshibki => "краткоепредставлениеошибки",
            BuiltinId::Sokrlp => "сокрлп",
            BuiltinId::Kodsimvola => "кодсимвола",
            BuiltinId::Format => "формат",
            BuiltinId::Tekuschayadata => "текущаядата",
            BuiltinId::Tekuschayauniversalnayadata => "текущаяуниверсальнаядата",
            BuiltinId::Mestnoevremya => "местноевремя",
            BuiltinId::Universalnoevremya => "универсальноевремя",
            BuiltinId::God => "год",
            BuiltinId::Mesyats => "месяц",
            BuiltinId::Den => "день",
            BuiltinId::Chas => "час",
            BuiltinId::Minuta => "минута",
            BuiltinId::Sekunda => "секунда",
            BuiltinId::Tsel => "цел",
            BuiltinId::Xmlstroka => "xmlстрока",
            BuiltinId::Xmlznachenie => "xmlзначение",
            BuiltinId::Kodirovatstroku => "кодироватьстроку",
            BuiltinId::Raskodirovatstroku => "раскодироватьстроку",
            BuiltinId::Data => "дата",
            BuiltinId::Tekuschiykatalog => "текущийкаталог",
            BuiltinId::Ustanovittekuschiykatalog => "установитьтекущийкаталог",
            BuiltinId::Katalogprogrammy => "каталогпрограммы",
            BuiltinId::Poluchitrazdelitelputi => "получитьразделительпути",
            BuiltinId::Etofayl => "этофайл",
            BuiltinId::Etokatalog => "этокаталог",
            BuiltinId::Tekuschayauniversalnayadatavmillisekundah => {
                "текущаяуниверсальнаядатавмиллисекундах"
            }
            BuiltinId::Pustayastroka => "пустаястрока",
            BuiltinId::Poluchitimyavremennogofayla => "получитьимявременногофайла",
            BuiltinId::Udalitfayly => "удалитьфайлы",
            BuiltinId::Katalogvremennyhfaylov => "каталогвременныхфайлов",
            BuiltinId::Sozdatkatalog => "создатькаталог",
            BuiltinId::Naytifayly => "найтифайлы",
            BuiltinId::Poluchitmaskuvsefayly => "получитьмаскувсефайлы",
            BuiltinId::Kopirovatfayl => "копироватьфайл",
            BuiltinId::Peremestitfayl => "переместитьфайл",
            BuiltinId::Poluchitperemennuyusredy => "получитьпеременнуюсреды",
            BuiltinId::Znacheniezapolneno => "значениезаполнено",
            BuiltinId::Priostanovit => "приостановить",
            BuiltinId::Osvoboditobekt => "освободитьобъект",
            BuiltinId::Vyipolnitsborkumusora => "выполнитьсборкумусора",
            BuiltinId::Podklyuchitvneshnyuyukomponentu => "подключитьвнешнююкомпоненту",
            BuiltinId::Strpodobnaporegulyarnomuvyrazheniyu => "стрподобнапорегулярномувыражению",
            BuiltinId::Strnaytiporegulyarnomuvyrazheniyu => "стрнайтипорегулярномувыражению",
            BuiltinId::Strnaytivseporegulyarnomuvyrazheniyu => "стрнайтивсепорегулярномувыражению",
            BuiltinId::Strzamenitporegulyarnomuvyrazheniyu => "стрзаменитьпорегулярномувыражению",
            BuiltinId::Poluchitbuferdvoichnyhdanxizstroki => "получитьбуфердвоичныхданныхизстроки",
            BuiltinId::Poluchitstrokuizbuferdvoichnyhdanx => "получитьстрокуизбуферадвоичныхданных",
            BuiltinId::Poluchitdvoichnyedannyeizbuferadvoichnyhdanx => {
                "получитьдвоичныеданныеизбуферадвоичныхданных"
            }
            BuiltinId::Poluchitbuferdvoichnyhdanxizdvoichnyhdanx => {
                "получитьбуфердвоичныхданныхиздвоичныхданных"
            }
            BuiltinId::Poluchithexstrokuizdvoichnyhdanx => "получитьhexстрокуиздвоичныхданных",
            BuiltinId::Poluchithexstrokuizbuferadvoichnyhdanx => {
                "получитьhexстрокуизбуферадвоичныхданных"
            }
            BuiltinId::Poluchitdvoichnyedannyeizhexstroki => "получитьдвоичныеданныеизhexстроки",
            BuiltinId::Poluchitbuferdvoichnyhdanxizhexstroki => {
                "получитьбуфердвоичныхданныхизhexстроки"
            }
            BuiltinId::Poluchitbuferdvoichnyhdanxizhexbuferadvoichnyhdanx => {
                "получитьбуфердвоичныхданныхизhexбуферадвоичныхданных"
            }
            BuiltinId::Poluchitdvoichnyedannyeizhexdvoichnyhdanx => {
                "получитьдвоичныеданныеизhexдвоичныхданных"
            }
            BuiltinId::Poluchithexbuferdvoichnyhdanxizbuferadvoichnyhdanx => {
                "получитьhexбуфердвоичныхданныхизбуферадвоичныхданных"
            }
            BuiltinId::Poluchithexdvoichnyedannyeizdvoichnyhdanx => {
                "получитьhexдвоичныеданныеиздвоичныхданных"
            }
            BuiltinId::Poluchitbase64strokuizdvoichnyhdanx => {
                "получитьbase64строкуиздвоичныхданных"
            }
            BuiltinId::Poluchitbase64strokuizbuferadvoichnyhdanx => {
                "получитьbase64строкуизбуферадвоичныхданных"
            }
            BuiltinId::Poluchitdvoichnyedannyeizbase64stroki => {
                "получитьдвоичныеданныеизbase64строки"
            }
            BuiltinId::Poluchitbuferdvoichnyhdanxizbase64stroki => {
                "получитьбуфердвоичныхданныхизbase64строки"
            }
            BuiltinId::Poluchitdvoichnyedannyeizbase64dvoichnyhdanx => {
                "получитьдвоичныеданныеизbase64двоичныхданных"
            }
            BuiltinId::Poluchitbase64buferdvoichnyhdanxizbuferadvoichnyhdanx => {
                "получитьbase64буфердвоичныхданныхизбуферадвоичныхданных"
            }
            BuiltinId::Poluchitbuferdvoichnyhdanxizbase64buferadvoichnyhdanx => {
                "получитьбуфердвоичныхданныхизbase64буферадвоичныхданных"
            }
            BuiltinId::Poluchitbase64dvoichnyedannyeizdvoichnyhdanx => {
                "получитьbase64двоичныеданныеиздвоичныхданных"
            }
            BuiltinId::Soedinitdvoichnyedannye => "соединитьдвоичныеданные",
            BuiltinId::Razdelitdvoichnyedannye => "разделитьдвоичныеданные",
            BuiltinId::Sokrp => "сокрп",
            BuiltinId::Peremennyesredy => "переменныесреды",
            BuiltinId::Ustanovitperemennuyusredy => "установитьпеременнуюсреды",
            BuiltinId::Zavershitrabotu => "завершитьработу",
            BuiltinId::Sozdatprotsess => "создатьпроцесс",
            BuiltinId::Zapustitprilozhenie => "запуститьприложение",
            BuiltinId::Tekuschiiprotes => "текущийпроцесс",
            BuiltinId::Naytiprotsessypoimeni => "найтипроцессыпоимени",
            BuiltinId::Naytiprotsesspoidientifikatoru => "найтипроцесспоидентификатору",
            BuiltinId::Nachalonedeli => "началонедели",
            BuiltinId::Konetsnedeli => "конецнедели",
            BuiltinId::Chasovoypoyas => "часовойпояс",
            BuiltinId::Poluchitdopustimyechasovyepoyasa => "получитьдопустимыечасовыепояса",
            BuiltinId::Predstavleniechasovogopoyasa => "представлениечасовогопояса",
            BuiltinId::Smescheniestandartnogovremeni => "смещениестандартноговремени",
            BuiltinId::Vyizvatssobytie => "вызватьсобытие",
        }
    }
}

pub fn lookup_builtin(name: &str) -> Option<BuiltinId> {
    match name {
        "побитовоеи" => Some(BuiltinId::Pobitovoei),
        "побитовоеине" => Some(BuiltinId::Pobitovoeine),
        "побитовоеили" => Some(BuiltinId::Pobitovoeili),
        "побитовоеисключительноеили" => {
            Some(BuiltinId::Pobitovoeisklyuchitelnoeili)
        }
        "побитовыйсдвигвлево" => Some(BuiltinId::Pobitovyysdvigvlevo),
        "побитовыйсдвигвправо" => Some(BuiltinId::Pobitovyysdvigvpravo),
        "установитьбит" => Some(BuiltinId::Ustanovitbit),
        "проверитьбит" => Some(BuiltinId::Proveritbit),
        "проверитьпобитовоймаске" => Some(BuiltinId::Proveritpobitovoymaske),
        "стрначинаетсяс" | "strstartswith" => Some(BuiltinId::Strnachinaetsyas),
        "стрзаканчиваетсяна" | "strendswith" => {
            Some(BuiltinId::Strzakanchivaetsyana)
        }
        "стрразделить" | "strsplit" => Some(BuiltinId::Strrazdelit),
        "стршаблон" => Some(BuiltinId::Strshablon),
        "стрсоединить" => Some(BuiltinId::Strsoedinit),
        "стрнайти" | "найти" => Some(BuiltinId::Strnayti),
        "стрчисловхождений" | "stroccurrencecount" => {
            Some(BuiltinId::Strchislovhozhdeniy)
        }
        "стрчислострок" | "strlinecount" => Some(BuiltinId::Strchislostrok),
        "стрполучитьстроку" | "strgetline" => Some(BuiltinId::Strpoluchitstroku),
        "сред" | "mid" => Some(BuiltinId::Sred),
        "лев" | "left" => Some(BuiltinId::Lev),
        "прав" | "right" => Some(BuiltinId::Prav),
        "символ" | "char" => Some(BuiltinId::Simvol),
        "стрзаменить" => Some(BuiltinId::Strzamenit),
        "нстр" => Some(BuiltinId::Nstr),
        "врег" | "upper" => Some(BuiltinId::Vreg),
        "нрег" | "lower" => Some(BuiltinId::Nreg),
        "трег" | "title" => Some(BuiltinId::Treg),
        "стрсравнить" | "strcompare" => Some(BuiltinId::Strsravnit),
        "окр" | "round" => Some(BuiltinId::Okr),
        "log" => Some(BuiltinId::Log),
        "log10" => Some(BuiltinId::Log10),
        "sin" => Some(BuiltinId::Sin),
        "cos" => Some(BuiltinId::Cos),
        "tan" => Some(BuiltinId::Tan),
        "asin" => Some(BuiltinId::Asin),
        "acos" => Some(BuiltinId::Acos),
        "atan" => Some(BuiltinId::Atan),
        "exp" => Some(BuiltinId::Exp),
        "pow" => Some(BuiltinId::Pow),
        "мин" | "min" => Some(BuiltinId::Min),
        "макс" | "max" => Some(BuiltinId::Maks),
        "прочитатьjson" => Some(BuiltinId::Prochitatjson),
        "записатьjson" => Some(BuiltinId::Zapisatjson),
        "прочитатьдатуjson" => Some(BuiltinId::Prochitatdatujson),
        "записатьдатуjson" => Some(BuiltinId::Zapisatdatujson),
        "base64строка" | "base64string" => Some(BuiltinId::Base64stroka),
        "base64значение" | "base64value" => Some(BuiltinId::Base64znachenie),
        "получитьдвоичныеданныеизстроки" | "getbinarydatafromstring" => {
            Some(BuiltinId::Poluchitdvoichnyedannyeizstroki)
        }
        "получитьстрокуиздвоичныхданных" | "getstringfrombinarydata" => {
            Some(BuiltinId::Poluchitstrokuizdvoichnyhdannyh)
        }
        "тип" => Some(BuiltinId::Tip),
        "типзнч" => Some(BuiltinId::Tipznch),
        "строка" => Some(BuiltinId::Stroka),
        "число" => Some(BuiltinId::Chislo),
        "стрдлина" => Some(BuiltinId::Strdlina),
        "сообщить" => Some(BuiltinId::Soobschit),
        "загрузитьсценарийизстроки" => {
            Some(BuiltinId::Zagruzitstsenariyizstroki)
        }
        "описаниеошибки" => Some(BuiltinId::Opisanieoshibki),
        "информацияобошибке" => Some(BuiltinId::Informatsiyaoboshibke),
        "заполнитьзначениясвойств" => {
            Some(BuiltinId::Zapolnitznacheniyasvoystv)
        }
        "объединитьпути" => Some(BuiltinId::Obedinitputi),
        "подробноепредставлениеошибки" => {
            Some(BuiltinId::Podrobnoepredstavlenieoshibki)
        }
        "краткоепредставлениеошибки" => {
            Some(BuiltinId::Kratkoepredstavlenieoshibki)
        }
        "сокрлп" => Some(BuiltinId::Sokrlp),
        "кодсимвола" => Some(BuiltinId::Kodsimvola),
        "формат" => Some(BuiltinId::Format),
        "текущаядата" => Some(BuiltinId::Tekuschayadata),
        "текущаяуниверсальнаядата" => {
            Some(BuiltinId::Tekuschayauniversalnayadata)
        }
        "местноевремя" => Some(BuiltinId::Mestnoevremya),
        "универсальноевремя" => Some(BuiltinId::Universalnoevremya),
        "год" => Some(BuiltinId::God),
        "месяц" => Some(BuiltinId::Mesyats),
        "день" => Some(BuiltinId::Den),
        "час" => Some(BuiltinId::Chas),
        "минута" => Some(BuiltinId::Minuta),
        "секунда" => Some(BuiltinId::Sekunda),
        "цел" => Some(BuiltinId::Tsel),
        "xmlстрока" => Some(BuiltinId::Xmlstroka),
        "xmlзначение" => Some(BuiltinId::Xmlznachenie),
        "кодироватьстроку" => Some(BuiltinId::Kodirovatstroku),
        "раскодироватьстроку" => Some(BuiltinId::Raskodirovatstroku),
        "дата" | "date" => Some(BuiltinId::Data),
        "текущийкаталог" => Some(BuiltinId::Tekuschiykatalog),
        "установитьтекущийкаталог" => {
            Some(BuiltinId::Ustanovittekuschiykatalog)
        }
        "каталогпрограммы" => Some(BuiltinId::Katalogprogrammy),
        "получитьразделительпути" => Some(BuiltinId::Poluchitrazdelitelputi),
        "этофайл" | "isfile" => Some(BuiltinId::Etofayl),
        "этокаталог" | "isdir" => Some(BuiltinId::Etokatalog),
        "текущаяуниверсальнаядатавмиллисекундах" => {
            Some(BuiltinId::Tekuschayauniversalnayadatavmillisekundah)
        }
        "пустаястрока" => Some(BuiltinId::Pustayastroka),
        "получитьимявременногофайла" => {
            Some(BuiltinId::Poluchitimyavremennogofayla)
        }
        "удалитьфайлы" | "deletefiles" => Some(BuiltinId::Udalitfayly),
        "каталогвременныхфайлов" => Some(BuiltinId::Katalogvremennyhfaylov),
        "создатькаталог" => Some(BuiltinId::Sozdatkatalog),
        "найтифайлы" | "findfiles" => Some(BuiltinId::Naytifayly),
        "получитьмаскувсефайлы" | "getallfilesmask" => {
            Some(BuiltinId::Poluchitmaskuvsefayly)
        }
        "копироватьфайл" | "copyfile" => Some(BuiltinId::Kopirovatfayl),
        "переместитьфайл" | "movefile" => Some(BuiltinId::Peremestitfayl),
        "получитьпеременнуюсреды" | "getenvironmentvariable" => {
            Some(BuiltinId::Poluchitperemennuyusredy)
        }
        "значениезаполнено" => Some(BuiltinId::Znacheniezapolneno),
        "приостановить" | "sleep" => Some(BuiltinId::Priostanovit),
        "освободитьобъект" | "freeobject" => Some(BuiltinId::Osvoboditobekt),
        "выполнитьсборкумусора" | "rungarbagecollection" => {
            Some(BuiltinId::Vyipolnitsborkumusora)
        }
        "подключитьвнешнююкомпоненту" => {
            Some(BuiltinId::Podklyuchitvneshnyuyukomponentu)
        }
        "стрподобнапорегулярномувыражению" | "strlikebyregularexpression" => {
            Some(BuiltinId::Strpodobnaporegulyarnomuvyrazheniyu)
        }
        "стрнайтипорегулярномувыражению" | "strfindbyregularexpression" => {
            Some(BuiltinId::Strnaytiporegulyarnomuvyrazheniyu)
        }
        "стрнайтивсепорегулярномувыражению" | "strfindallbyregularexpression" => {
            Some(BuiltinId::Strnaytivseporegulyarnomuvyrazheniyu)
        }
        "стрзаменитьпорегулярномувыражению" | "strreplacebyregularexpression" => {
            Some(BuiltinId::Strzamenitporegulyarnomuvyrazheniyu)
        }
        "получитьбуфердвоичныхданныхизстроки" => {
            Some(BuiltinId::Poluchitbuferdvoichnyhdanxizstroki)
        }
        "получитьстрокуизбуферадвоичныхданных" => {
            Some(BuiltinId::Poluchitstrokuizbuferdvoichnyhdanx)
        }
        "получитьдвоичныеданныеизбуферадвоичныхданных" => {
            Some(BuiltinId::Poluchitdvoichnyedannyeizbuferadvoichnyhdanx)
        }
        "получитьбуфердвоичныхданныхиздвоичныхданных" => {
            Some(BuiltinId::Poluchitbuferdvoichnyhdanxizdvoichnyhdanx)
        }
        "получитьhexстрокуиздвоичныхданных" => {
            Some(BuiltinId::Poluchithexstrokuizdvoichnyhdanx)
        }
        "получитьhexстрокуизбуферадвоичныхданных" => {
            Some(BuiltinId::Poluchithexstrokuizbuferadvoichnyhdanx)
        }
        "получитьдвоичныеданныеизhexстроки" => {
            Some(BuiltinId::Poluchitdvoichnyedannyeizhexstroki)
        }
        "получитьбуфердвоичныхданныхизhexстроки" => {
            Some(BuiltinId::Poluchitbuferdvoichnyhdanxizhexstroki)
        }
        "получитьбуфердвоичныхданныхизhexбуферадвоичныхданных" => {
            Some(BuiltinId::Poluchitbuferdvoichnyhdanxizhexbuferadvoichnyhdanx)
        }
        "получитьдвоичныеданныеизhexдвоичныхданных" => {
            Some(BuiltinId::Poluchitdvoichnyedannyeizhexdvoichnyhdanx)
        }
        "получитьhexбуфердвоичныхданныхизбуферадвоичныхданных" => {
            Some(BuiltinId::Poluchithexbuferdvoichnyhdanxizbuferadvoichnyhdanx)
        }
        "получитьhexдвоичныеданныеиздвоичныхданных" => {
            Some(BuiltinId::Poluchithexdvoichnyedannyeizdvoichnyhdanx)
        }
        "получитьbase64строкуиздвоичныхданных" => {
            Some(BuiltinId::Poluchitbase64strokuizdvoichnyhdanx)
        }
        "получитьbase64строкуизбуферадвоичныхданных" => {
            Some(BuiltinId::Poluchitbase64strokuizbuferadvoichnyhdanx)
        }
        "получитьдвоичныеданныеизbase64строки" => {
            Some(BuiltinId::Poluchitdvoichnyedannyeizbase64stroki)
        }
        "получитьбуфердвоичныхданныхизbase64строки" => {
            Some(BuiltinId::Poluchitbuferdvoichnyhdanxizbase64stroki)
        }
        "получитьдвоичныеданныеизbase64двоичныхданных" => {
            Some(BuiltinId::Poluchitdvoichnyedannyeizbase64dvoichnyhdanx)
        }
        "получитьbase64буфердвоичныхданныхизбуферадвоичныхданных" => {
            Some(BuiltinId::Poluchitbase64buferdvoichnyhdanxizbuferadvoichnyhdanx)
        }
        "получитьбуфердвоичныхданныхизbase64буферадвоичныхданных" => {
            Some(BuiltinId::Poluchitbuferdvoichnyhdanxizbase64buferadvoichnyhdanx)
        }
        "получитьbase64двоичныеданныеиздвоичныхданных" => {
            Some(BuiltinId::Poluchitbase64dvoichnyedannyeizdvoichnyhdanx)
        }
        "соединитьдвоичныеданные" => {
            Some(BuiltinId::Soedinitdvoichnyedannye)
        }
        "разделитьдвоичныеданные" => {
            Some(BuiltinId::Razdelitdvoichnyedannye)
        }
        "сокрп" => Some(BuiltinId::Sokrp),
        "переменныесреды" | "environmentvariables" => {
            Some(BuiltinId::Peremennyesredy)
        }
        "установитьпеременнуюсреды" | "setenvironmentvariable" => {
            Some(BuiltinId::Ustanovitperemennuyusredy)
        }
        "завершитьработу" | "exit" => Some(BuiltinId::Zavershitrabotu),
        "создатьпроцесс" | "createprocess" => Some(BuiltinId::Sozdatprotsess),
        "запуститьприложение" | "runapp" => Some(BuiltinId::Zapustitprilozhenie),
        "текущийпроцесс" | "currentprocess" => Some(BuiltinId::Tekuschiiprotes),
        "найтипроцессыпоимени" | "findprocessesbyname" => {
            Some(BuiltinId::Naytiprotsessypoimeni)
        }
        "найтипроцесспоидентификатору" | "findprocessbyid" => {
            Some(BuiltinId::Naytiprotsesspoidientifikatoru)
        }
        "началонедели" | "begofweek" => Some(BuiltinId::Nachalonedeli),
        "конецнедели" | "endofweek" => Some(BuiltinId::Konetsnedeli),
        "часовойпояс" | "timezone" => Some(BuiltinId::Chasovoypoyas),
        "получитьдопустимыечасовыепояса" | "getavailabletimezones" => {
            Some(BuiltinId::Poluchitdopustimyechasovyepoyasa)
        }
        "представлениечасовогопояса" | "timezonepresentation" => {
            Some(BuiltinId::Predstavleniechasovogopoyasa)
        }
        "смещениестандартноговремени" | "standardtimeoffset" => {
            Some(BuiltinId::Smescheniestandartnogovremeni)
        }
        "вызватьсобытие" | "raiseevent" => Some(BuiltinId::Vyizvatssobytie),
        _ => None,
    }
}
