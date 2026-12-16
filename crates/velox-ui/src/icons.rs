use dioxus::prelude::*;

#[component]
pub fn IconPlay(#[props(default = 14)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "currentColor",
            "aria-hidden": "true",
            polygon { points: "6 4 20 12 6 20 6 4" }
        }
    }
}

#[component]
pub fn IconStop(#[props(default = 14)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "currentColor",
            "aria-hidden": "true",
            rect { x: "5", y: "5", width: "14", height: "14", rx: "2.5" }
        }
    }
}

#[component]
pub fn IconGlobe(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            circle { cx: "12", cy: "12", r: "9.5" }
            path { d: "M2.5 12h19" }
            path { d: "M12 2.5a14.5 14.5 0 0 1 0 19 14.5 14.5 0 0 1 0-19Z" }
        }
    }
}

#[component]
pub fn IconFolder(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: "M3 7a2 2 0 0 1 2-2h4.4l2 2.2H19a2 2 0 0 1 2 2v8.8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z" }
        }
    }
}

#[component]
pub fn IconTerminal(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            rect { x: "3", y: "4", width: "18", height: "16", rx: "2.5" }
            polyline { points: "7.5 10 10.5 12.5 7.5 15" }
            line { x1: "12.5", y1: "15", x2: "16.5", y2: "15" }
        }
    }
}

#[component]
pub fn IconDatabase(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            ellipse { cx: "12", cy: "5.5", rx: "8", ry: "3" }
            path { d: "M4 5.5v13c0 1.66 3.58 3 8 3s8-1.34 8-3v-13" }
            path { d: "M4 12c0 1.66 3.58 3 8 3s8-1.34 8-3" }
        }
    }
}

#[component]
pub fn IconServer(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            rect { x: "3", y: "4", width: "18", height: "6.5", rx: "2" }
            rect { x: "3", y: "13.5", width: "18", height: "6.5", rx: "2" }
            circle { cx: "7", cy: "7.25", r: "0.9", fill: "currentColor" }
            circle { cx: "7", cy: "16.75", r: "0.9", fill: "currentColor" }
        }
    }
}

#[component]
pub fn IconActivity(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.85",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            polyline { points: "3 12 7 12 10 5 14 19 17 12 21 12" }
        }
    }
}

#[component]
pub fn IconPackage(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: "M12 3 4 7.5v9L12 21l8-4.5v-9L12 3Z" }
            path { d: "M4 7.5 12 12l8-4.5" }
            path { d: "M12 12v9" }
        }
    }
}

#[component]
pub fn IconSliders(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            line { x1: "4", y1: "8", x2: "20", y2: "8" }
            line { x1: "4", y1: "16", x2: "20", y2: "16" }
            circle { cx: "9", cy: "8", r: "2", fill: "currentColor" }
            circle { cx: "15", cy: "16", r: "2", fill: "currentColor" }
        }
    }
}

#[component]
pub fn IconFileText(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8Z" }
            polyline { points: "14 3 14 8 19 8" }
            line { x1: "9", y1: "13", x2: "15", y2: "13" }
            line { x1: "9", y1: "17", x2: "13", y2: "17" }
        }
    }
}

#[component]
pub fn IconHardDrive(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: "M4 13.5 6.8 6.2A2 2 0 0 1 8.66 5h6.68a2 2 0 0 1 1.86 1.2L20 13.5" }
            rect { x: "3", y: "13.5", width: "18", height: "6", rx: "2" }
            circle { cx: "7.5", cy: "16.5", r: "0.9", fill: "currentColor" }
        }
    }
}

#[component]
pub fn IconDownload(#[props(default = 15)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.9",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: "M12 4v11" }
            polyline { points: "7.5 11.5 12 16 16.5 11.5" }
            path { d: "M4 19h16" }
        }
    }
}

#[component]
pub fn IconRefresh(#[props(default = 14)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.85",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: "M20 11a8 8 0 0 0-14.2-4.8L4 8" }
            polyline { points: "4 4 4 8 8 8" }
            path { d: "M4 13a8 8 0 0 0 14.2 4.8L20 16" }
            polyline { points: "20 20 20 16 16 16" }
        }
    }
}

#[component]
pub fn IconExternalLink(#[props(default = 14)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.85",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: "M14 4h6v6" }
            path { d: "M10 14 20 4" }
            path { d: "M18 13v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h5" }
        }
    }
}

#[component]
pub fn IconClose(#[props(default = 14)] size: u32) -> Element {
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "2",
            stroke_linecap: "round",
            "aria-hidden": "true",
            line { x1: "6", y1: "6", x2: "18", y2: "18" }
            line { x1: "18", y1: "6", x2: "6", y2: "18" }
        }
    }
}
