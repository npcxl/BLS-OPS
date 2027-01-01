//! Airlock Atelier line glyphs. Brand marks retain their own artwork.
pub(super) struct Art {
    pub full: &'static [u8],
    pub layers: &'static [&'static [u8]],
}

macro_rules! artwork {
    ($($name:ident => ($full:literal, [$($layer:literal),+ $(,)?])),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($name),+, Docker, Kubernetes, Nginx, Systemd, Git }

        impl Icon {
            #[cfg(test)]
            pub(super) const ALL: &[Self] = &[$(Self::$name),+];

            pub(super) fn art(self) -> Art {
                match self {
                    $(Self::$name => Art {
                        full: $full,
                        layers: const { &[$($layer),+] },
                    }),+,
                    // Single-colour masks for surfaces which only accept a tint.
                    Self::Docker => Self::Container.art(),
                    Self::Kubernetes => Self::Boxes.art(),
                    Self::Nginx => Self::ReverseProxy.art(),
                    Self::Systemd => Self::ServiceUnit.art(),
                    Self::Git => Self::GitBranch.art(),
                }
            }

            pub(crate) fn svg_bytes(self) -> &'static [u8] { self.art().full }
        }
    };
}

include!(concat!(env!("OUT_DIR"), "/atelier.rs"));
