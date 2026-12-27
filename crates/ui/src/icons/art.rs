//! All layers share a 24-unit viewport. The still mask and animation layers
//! come from the same paths so an icon never changes shape on pointer entry.
pub(super) struct Art {
    pub full: &'static [u8],
    pub layers: &'static [&'static [u8]],
}

macro_rules! mask {
    ($($path:literal),+) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.75" stroke-linejoin="round" stroke-linecap="round">"#,
            $(r#"<path d=""#, $path, r#""/>"#,)+
            "</svg>"
        ).as_bytes()
    };
}

macro_rules! artwork {
    ($($name:ident => [$($path:literal),+]),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($name),+ }

        impl Icon {
            #[cfg(test)]
            pub(super) const ALL: &[Self] = &[$(Self::$name),+];

            pub(super) fn art(self) -> Art {
                match self {
                    $(Self::$name => Art {
                        full: mask!($($path),+),
                        layers: const { &[$(mask!($path)),+] },
                    }),+
                }
            }
        }
    };
}

artwork! {
    Back => ["M20 12H4M10.5 5.5 4 12l6.5 6.5"],
    Forward => ["M4 12h16M13.5 5.5 20 12l-6.5 6.5"],
    Lock => ["M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2ZM12 14v3","M8 10V7a4 4 0 0 1 8 0v3"],
    Clock => ["M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0","M12 6v6l4 2"],
    FolderOpen => ["M3 19V6q0-2 2-2h4l3 3h7q2 0 2 2","M3 19l3-7h16l-3 8H4Z"],
    Git => ["M6 3v12M18 9v1q0 7-9 7","M9 18a3 3 0 1 1-6 0 3 3 0 1 1 6 0M21 6a3 3 0 1 1-6 0 3 3 0 1 1 6 0"],
    Info => ["M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0","M12 11v5M12 7.8v.2"],
    Tune => ["M3 7h8M15 7h6M3 17h4M11 17h10","M15 7a2 2 0 1 1-4 0 2 2 0 1 1 4 0M11 17a2 2 0 1 1-4 0 2 2 0 1 1 4 0"],
    Sun => ["M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0",
        "M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1 1M18 18l1 1M5 19l1-1M18 6l1-1"],
    Moon => ["M20.8 14A9 9 0 0 1 10 3.2 9 9 0 1 0 20.8 14Z"],
    Languages => ["M2 5h12M8 2v3M12 5Q11 13 3 16M5 9l6 6",
        "M12 21l5-12 5 12M14 17h6"],
    Plug => ["M8 7V3M16 7V3",
        "M5 8h14v3a7 7 0 0 1-14 0ZM12 18v3"],
    Memory => ["M12 6a3.5 3.5 0 0 0-7 0v1a5 5 0 0 0-1 8 4.5 4.5 0 0 0 8 4 4.5 4.5 0 0 0 8-4 5 5 0 0 0-1-8V6a3.5 3.5 0 0 0-7 0v13",
        "M5 7q3 0 3 3M16 14q0-3 4-3",
        "M4 15q3-1 4 1M19 7q-3 1-3 3"],
    Bell => ["M5.5 10.5a6.5 6.5 0 0 1 13 0q0 4 2 6 .8 1.5-1 1.5h-15q-1.8 0-1-1.5 2-2 2-6ZM12 2v2",
        "M10 21q2 1 4 0"],
    Diff => ["M7 3h7l5 5v11q0 2-2 2H7q-2 0-2-2V5q0-2 2-2ZM14 3v5h5",
        "M9 11h5M11.5 8.5v5",
        "M9 17h5"],
    Home => ["M3 10.5 10.7 4q1.3-1.1 2.6 0L21 10.5",
        "M5 9v9.5q0 2 2 2h3V14h4v6.5h3q2 0 2-2V9"],
    History => ["M3 5v5h5M3 10a9 9 0 1 1 1 7",
        "M12 7v5l4 2"],
    Shield => ["M12 2 20 5v6q0 7-8 11-8-4-8-11V5Z",
        "M8 12l3 3 5-6"],
    More => ["M4 12h1",
        "M11.5 12h1",
        "M19 12h1"],
    File => ["M7 3h7l5 5v11q0 2-2 2H7q-2 0-2-2V5q0-2 2-2ZM14 3v5h5",
        "M9 13h6M9 17h4"],
    Download => ["M4 15v3q0 2 2 2h12q2 0 2-2v-3",
        "M12 3v12M7 10l5 5 5-5"],
    Upload => ["M4 15v3q0 2 2 2h12q2 0 2-2v-3",
        "M12 15V3M7 8l5-5 5 5"],
    Expand => ["M4 10V4h6M14 4h6v6M20 14v6h-6M10 20H4v-6"],
    Restore => ["M10 4v6H4M14 4v6h6M20 14h-6v6M4 14h6v6"],
    SortAscending => ["M7 20V4M3.5 7.5 7 4l3.5 3.5", "M13 6h2M13 12h5M13 18h7"],
    SortDescending => ["M7 4v16M3.5 16.5 7 20l3.5-3.5", "M13 6h7M13 12h5M13 18h2"],
    Refresh => ["M20 4v6h-6M20 10a8.5 8.5 0 1 0-.8 7"],
    Paperclip => ["M20 11 11 20a6 6 0 0 1-8-8l9-9a4 4 0 0 1 6 6l-9 9a2 2 0 0 1-3-3l9-9"],
    Terminal => ["M4 5.5 10.5 12 4 18.5",
        "M13 18.5h7"],
    Display => ["M4 4h16q2 0 2 2v9q0 2-2 2H4q-2 0-2-2V6q0-2 2-2Z","M12 17v4M8 21h8"],
    Pencil => ["M3 21l1.4-5.4L17 3a2.8 2.8 0 0 1 4 4L8.4 19.6Z","M15.5 4.5l4 4"],
    Workflow => ["M3 4q0-1 1-1h6q1 0 1 1v6q0 1-1 1H4q-1 0-1-1Z M7 11v5q0 1 1 1h5","M13 14q0-1 1-1h6q1 0 1 1v6q0 1-1 1h-6q-1 0-1-1Z"],
    ContextRing => ["M19.00 12.00L23.00 12.00M18.76 13.81L22.63 14.85M18.06 15.50L21.53 17.50M16.95 16.95L19.78 19.78M15.50 18.06L17.50 21.53M13.81 18.76L14.85 22.63M12.00 19.00L12.00 23.00M10.19 18.76L9.15 22.63M8.50 18.06L6.50 21.53M7.05 16.95L4.22 19.78M5.94 15.50L2.47 17.50M5.24 13.81L1.37 14.85M5.00 12.00L1.00 12.00M5.24 10.19L1.37 9.15M5.94 8.50L2.47 6.50M7.05 7.05L4.22 4.22M8.50 5.94L6.50 2.47M10.19 5.24L9.15 1.37M12.00 5.00L12.00 1.00M13.81 5.24L14.85 1.37M15.50 5.94L17.50 2.47M16.95 7.05L19.78 4.22M18.06 8.50L21.53 6.50M18.76 10.19L22.63 9.15"],
    Compose => ["M12 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-6",
        "M17 4l3 3m-9 3 7-7q1-1 2 0l1 1q1 1 0 2l-7 7-4 1Z"],
    Search => ["M17.5 10.5a7 7 0 1 1-14 0 7 7 0 1 1 14 0ZM16 16l5 5"],
    Settings => ["M10 2.5h4l.7 2.4 2 .9 2.3-1 2 3.5-1.8 1.8v3.8l1.8 1.8-2 3.5-2.3-1-2 .9-.7 2.4h-4l-.7-2.4-2-.9-2.3 1-2-3.5 1.8-1.8v-3.8L3 8.3l2-3.5 2.3 1 2-.9Z",
        "M15.2 12a3.2 3.2 0 1 1-6.4 0 3.2 3.2 0 1 1 6.4 0"],
    LeftPanel => ["M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2Z",
        "M9 4v16"],
    RightPanel => ["M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2Z",
        "M15 4v16"],
    Chat => ["M8 18 3 21V8q0-4 4-4h10q4 0 4 4v6q0 4-4 4Z",
        "M8 11h.1",
        "M12 11h.1",
        "M16 11h.1"],
    Server => ["M5 3h14q2 0 2 2v3q0 2-2 2H5q-2 0-2-2V5q0-2 2-2ZM5 14h14q2 0 2 2v3q0 2-2 2H5q-2 0-2-2v-3q0-2 2-2Z",
        "M7 6.5h1",
        "M7 17.5h1"],
    Plus => ["M5 12h14M12 5v14"],
    Close => ["M6 6l12 12M6 18 18 6"],
    Tasks => ["M11 6h10M11 13h10M11 20h10M4 20h3",
        "M3 6l1.6 1.6L8 4",
        "M3 13l1.6 1.6L8 11"],
    Globe => ["M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM3 12h18","M12 3c-5 4-5 14 0 18 5-4 5-14 0-18"],
    Journal => ["M5 4h13v15H7q-3 0-3-3V4h1","M8 8h7M8 12h7M8 16h3"],
    Output => ["M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2Z","M7 9l3 3-3 3M13 15h4"],
    Pulse => ["M2 12h5l3-9 4 18 3-9h5"],
    Copy => ["M5 15q-2 0-2-2V5q0-2 2-2h8q2 0 2 2",
        "M11 9h8q2 0 2 2v8q0 2-2 2h-8q-2 0-2-2v-8q0-2 2-2Z"],
    ArrowDown => ["M12 4v16m-7-7 7 7 7-7"],
    Quote => ["M4 5h6v7l-4 6H3l3-6H4V5Zm11 0h6v7l-4 6h-3l3-6h-2V5Z"],
    Send => ["M21 3 14 21l-3.4-7.6L3 10 21 3Zm0 0L10.6 13.4"],
    Up => ["M6 15l6-6 6 6"],
    Down => ["M6 9l6 6 6-6"],
    Model => ["M12 2 21 7v10l-9 5-9-5V7ZM3.5 7.5 12 12l8.5-4.5M12 12v10M7.5 4.5l9 5"],
    Folder => ["M3 18V6q0-2 2-2h5l2 3h7q2 0 2 2v2",
        "M3 11h18v7q0 2-2 2H5q-2 0-2-2Z"],
    Next => ["M9 6l6 6-6 6"],
    Trash => ["M6 9l1 10q0 2 2 2h6q2 0 2-2l1-10M10 11v6M14 11v6",
        "M3 6h18M9 6V3h6v3"],
    Disk => ["M3 14 6 5h12l3 9v4q0 2-2 2H5q-2 0-2-2ZM3 14h18",
        "M7 17h1M11 17h1"],
    Network => ["M12 9v3M6 16v-4h12v4",
        "M9 3h6v6H9Z",
        "M3 16h6v5H3Z",
        "M15 16h6v5h-6Z"],
    Pin => ["M15.5 3l5.5 5.5m-11-1l6.5-3.5 3.5 3.5-3.5 6.5v4L6 7.5h4zM11 13l-8 8"],
    Star => ["M12 2.5l3 6 6.5 1-4.8 4.6 1.2 6.7-5.9-3.2-5.9 3.2 1.2-6.7-4.8-4.6 6.5-1Z"],
}
