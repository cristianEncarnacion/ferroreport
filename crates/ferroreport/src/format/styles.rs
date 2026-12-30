//! The date and time styles of each locale: the patterns of Java 21.0.13's
//! `DateFormat.getDateInstance`, `getTimeInstance` and `getDateTimeInstance` (FULL, LONG, MEDIUM,
//! SHORT) for every locale of the languages ferroreport has data for. A date and time puts the
//! two patterns together with the separator of the shorter of their styles, as Java does.
//! Generated; the locales with the same patterns share one entry.

/// One locale's styles, indexed as `java.text.DateFormat`'s: FULL (0), LONG, MEDIUM, SHORT (3).
pub(crate) struct Styles {
    pub date: [&'static str; 4],
    pub time: [&'static str; 4],
    /// What goes between the date and the time, by the shorter of the two styles.
    pub glue: [&'static str; 4],
}

/// de, de_AT, de_CH, de_DE, de_IT.
const DE: Styles = Styles {
    date: ["EEEE, d. MMMM y", "d. MMMM y", "dd.MM.y", "dd.MM.yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_US, en_MP.
const EN_US: Styles = Styles {
    date: ["EEEE, MMMM d, y", "MMMM d, y", "MMM d, y", "M/d/yy"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_001, en_AE, en_AG, en_SD.
const EN_001: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_AU, en_SG.
const EN_AU: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "d/M/yy"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_BE.
const EN_BE: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "dd MMM y", "dd/MM/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_BI.
const EN_BI: Styles = Styles {
    date: ["EEEE, MMMM d, y", "MMMM d, y", "MMM d, y", "M/d/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_BW.
const EN_BW: Styles = Styles {
    date: ["EEEE, dd MMMM y", "dd MMMM y", "dd MMM y", "dd/MM/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_BZ.
const EN_BZ: Styles = Styles {
    date: ["EEEE, dd MMMM y", "dd MMMM y", "dd-MMM-y", "dd/MM/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_CA.
const EN_CA: Styles = Styles {
    date: ["EEEE, MMMM d, y", "MMMM d, y", "MMM d, y", "y-MM-dd"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_CH.
const EN_CH: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "dd.MM.y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_DE, en_GB, en_KE, en_SI.
const EN_DE: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_DK.
const EN_DK: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["HH.mm.ss zzzz", "HH.mm.ss z", "HH.mm.ss", "HH.mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_FI.
const EN_FI: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["H.mm.ss zzzz", "H.mm.ss z", "H.mm.ss", "H.mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_HK.
const EN_HK: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "d/M/y"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_IE.
const EN_IE: Styles = Styles {
    date: ["EEEE d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_IL.
const EN_IL: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["H:mm:ss zzzz", "H:mm:ss z", "H:mm:ss", "H:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_IN.
const EN_IN: Styles = Styles {
    date: ["EEEE, d MMMM, y", "d MMMM y", "dd-MMM-y", "dd/MM/yy"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_MT.
const EN_MT: Styles = Styles {
    date: ["EEEE, d MMMM y", "dd MMMM y", "dd MMM y", "dd/MM/y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_MV.
const EN_MV: Styles = Styles {
    date: ["EEEE d MMMM y", "d MMMM y", "dd-MM-y", "d-M-yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [" ", " ", " ", " "],
};
/// en_NZ.
const EN_NZ: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d/MM/y", "d/MM/yy"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_PK.
const EN_PK: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "dd-MMM-y", "dd/MM/y"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_SE.
const EN_SE: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "y-MM-dd"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_ZA.
const EN_ZA: Styles = Styles {
    date: ["EEEE, dd MMMM y", "dd MMMM y", "dd MMM y", "y/MM/dd"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// en_ZW.
const EN_ZW: Styles = Styles {
    date: ["EEEE, dd MMMM y", "dd MMMM y", "dd MMM,y", "d/M/y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// es, es_EA, es_ES, es_GQ, es_IC.
const ES: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d MMM y", "d/M/yy"],
    time: ["H:mm:ss (zzzz)", "H:mm:ss z", "H:mm:ss", "H:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// es_419, es_AR, es_BR, es_BZ, es_CR, es_CU, es_EC, es_NI, es_PY, es_SV, es_UY.
const ES_419: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d MMM y", "d/M/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", " ", ", "],
};
/// es_BO.
const ES_BO: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d MMM 'de' y", "d/M/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", " ", ", "],
};
/// es_CL.
const ES_CL: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "dd-MM-y", "dd-MM-yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", " ", ", "],
};
/// es_CO.
const ES_CO: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d/MM/y", "d/MM/yy"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// es_DO, es_VE.
const ES_DO: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d MMM y", "d/M/yy"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", " ", ", "],
};
/// es_GT.
const ES_GT: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d/MM/y", "d/MM/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", " ", ", "],
};
/// es_HN.
const ES_HN: Styles = Styles {
    date: ["EEEE dd 'de' MMMM 'de' y", "dd 'de' MMMM 'de' y", "d MMM y", "d/M/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", " ", ", "],
};
/// es_MX.
const ES_MX: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d MMM y", "dd/MM/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", " ", ", "],
};
/// es_PA, es_PR.
const ES_PA: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "MM/dd/y", "MM/dd/yy"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", " ", ", "],
};
/// es_PE.
const ES_PE: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d MMM y", "d/MM/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", " ", ", "],
};
/// es_PH.
const ES_PH: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d MMM y", "d/M/yy"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// es_US.
const ES_US: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d MMM y", "d/M/y"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// fr, fr_BF, fr_BI, fr_BJ, fr_CD, fr_CF, fr_CG, fr_CI, fr_CM, fr_FR, fr_GA, fr_GN, fr_GQ, fr_HT, fr_KM, fr_LU, fr_MA, fr_MG, fr_MU, fr_NC, fr_NE, fr_PF, fr_RW, fr_SC, fr_SN, fr_TG, fr_WF.
const FR: Styles = Styles {
    date: ["EEEE d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", " "],
};
/// fr_BE.
const FR_BE: Styles = Styles {
    date: ["EEEE d MMMM y", "d MMMM y", "d MMM y", "d/MM/yy"],
    time: ["H 'h' mm 'min' ss 's' zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", " "],
};
/// fr_CA.
const FR_CA: Styles = Styles {
    date: ["EEEE d MMMM y", "d MMMM y", "d MMM y", "y-MM-dd"],
    time: ["HH 'h' mm 'min' ss 's' zzzz", "HH 'h' mm 'min' ss 's' z", "HH 'h' mm 'min' ss 's'", "HH 'h' mm"],
    glue: [", ", ", ", ", ", " "],
};
/// fr_CH.
const FR_CH: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "dd.MM.yy"],
    time: ["HH.mm:ss 'h' zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", " "],
};
/// fr_DJ, fr_DZ, fr_MR, fr_SY, fr_TD, fr_TN, fr_VU.
const FR_DJ: Styles = Styles {
    date: ["EEEE d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", " "],
};
/// fr_ML.
const FR_ML: Styles = Styles {
    date: ["EEEE d MMMM y", "d MMMM y", "d MMM y", "dd/MM/y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// it, it_IT.
const IT: Styles = Styles {
    date: ["EEEE d MMMM y", "d MMMM y", "d MMM y", "dd/MM/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [" ", " ", ", ", ", "],
};
/// it_CH.
const IT_CH: Styles = Styles {
    date: ["EEEE, d MMMM y", "d MMMM y", "d MMM y", "dd.MM.yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [" ", " ", ", ", ", "],
};
/// ja, ja_JP.
const JA: Styles = Styles {
    date: ["y\u{5E74}M\u{6708}d\u{65E5}EEEE", "y\u{5E74}M\u{6708}d\u{65E5}", "y/MM/dd", "y/MM/dd"],
    time: ["H\u{6642}mm\u{5206}ss\u{79D2} zzzz", "H:mm:ss z", "H:mm:ss", "H:mm"],
    glue: [" ", " ", " ", " "],
};
/// pt, pt_BR.
const PT: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "d 'de' MMM 'de' y", "dd/MM/y"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [" ", " ", " ", " "],
};
/// pt_MO.
const PT_MO: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "dd/MM/y", "dd/MM/yy"],
    time: ["h:mm:ss\u{202F}a zzzz", "h:mm:ss\u{202F}a z", "h:mm:ss\u{202F}a", "h:mm\u{202F}a"],
    glue: [", ", ", ", ", ", ", "],
};
/// pt_PT.
const PT_PT: Styles = Styles {
    date: ["EEEE, d 'de' MMMM 'de' y", "d 'de' MMMM 'de' y", "dd/MM/y", "dd/MM/yy"],
    time: ["HH:mm:ss zzzz", "HH:mm:ss z", "HH:mm:ss", "HH:mm"],
    glue: [", ", ", ", ", ", ", "],
};
/// th.
const TH: Styles = Styles {
    date: ["EEEEที่ d MMMM G y", "d MMMM G y", "d MMM y", "d/M/yy"],
    time: ["H นาฬิกา mm นาที ss วินาที zzzz", "H นาฬิกา mm นาที ss วินาที z", "HH:mm:ss", "HH:mm"],
    glue: [" ", " ", " ", " "],
};
/// th_TH, in the Buddhist calendar.
const TH_TH: Styles = Styles { date: ["EEEEที่ d MMMM GGGG y", "d MMMM y", "d MMM y", "d/M/yy"], ..TH };

/// The styles of the locale whose data is tagged `tag` (a [`Locale`](super::Locale)'s `tag`);
/// en_US's for a tag without data.
pub(crate) fn styles(tag: &str) -> &'static Styles {
    match tag {
        "de" | "de_AT" | "de_CH" | "de_DE" | "de_IT" => &DE,
        "en_001" | "en_AE" | "en_AG" | "en_SD" => &EN_001,
        "en_AU" | "en_SG" => &EN_AU,
        "en_BE" => &EN_BE,
        "en_BI" => &EN_BI,
        "en_BW" => &EN_BW,
        "en_BZ" => &EN_BZ,
        "en_CA" => &EN_CA,
        "en_CH" => &EN_CH,
        "en_DE" | "en_GB" | "en_KE" | "en_SI" => &EN_DE,
        "en_DK" => &EN_DK,
        "en_FI" => &EN_FI,
        "en_HK" => &EN_HK,
        "en_IE" => &EN_IE,
        "en_IL" => &EN_IL,
        "en_IN" => &EN_IN,
        "en_MT" => &EN_MT,
        "en_MV" => &EN_MV,
        "en_NZ" => &EN_NZ,
        "en_PK" => &EN_PK,
        "en_SE" => &EN_SE,
        "en_ZA" => &EN_ZA,
        "en_ZW" => &EN_ZW,
        "es" | "es_EA" | "es_ES" | "es_GQ" | "es_IC" => &ES,
        "es_419" | "es_AR" | "es_BR" | "es_BZ" | "es_CR" | "es_CU" | "es_EC" | "es_NI" | "es_PY" | "es_SV" | "es_UY" => &ES_419,
        "es_BO" => &ES_BO,
        "es_CL" => &ES_CL,
        "es_CO" => &ES_CO,
        "es_DO" | "es_VE" => &ES_DO,
        "es_GT" => &ES_GT,
        "es_HN" => &ES_HN,
        "es_MX" => &ES_MX,
        "es_PA" | "es_PR" => &ES_PA,
        "es_PE" => &ES_PE,
        "es_PH" => &ES_PH,
        "es_US" => &ES_US,
        "fr" | "fr_BF" | "fr_BI" | "fr_BJ" | "fr_CD" | "fr_CF" | "fr_CG" | "fr_CI" | "fr_CM" | "fr_FR" | "fr_GA" | "fr_GN"
        | "fr_GQ" | "fr_HT" | "fr_KM" | "fr_LU" | "fr_MA" | "fr_MG" | "fr_MU" | "fr_NC" | "fr_NE" | "fr_PF" | "fr_RW"
        | "fr_SC" | "fr_SN" | "fr_TG" | "fr_WF" => &FR,
        "fr_BE" => &FR_BE,
        "fr_CA" => &FR_CA,
        "fr_CH" => &FR_CH,
        "fr_DJ" | "fr_DZ" | "fr_MR" | "fr_SY" | "fr_TD" | "fr_TN" | "fr_VU" => &FR_DJ,
        "fr_ML" => &FR_ML,
        "it" | "it_IT" => &IT,
        "it_CH" => &IT_CH,
        "ja" | "ja_JP" => &JA,
        "pt" | "pt_BR" => &PT,
        "pt_MO" => &PT_MO,
        "pt_PT" => &PT_PT,
        "th" => &TH,
        "th_TH" => &TH_TH,
        _ => &EN_US,
    }
}
