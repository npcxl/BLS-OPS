//! A server value can only select an existing bundled mark. Never parse a URL
//! or use server input as an SVG, filesystem path, cache key or service adapter.
use super::*;

struct Mark {
    id: &'static str,
    svg: &'static str,
    dim: bool,
    images: [OnceLock<Arc<Image>>; 2],
}

impl Mark {
    const fn new(id: &'static str, svg: &'static str, dim: bool) -> Self {
        Self {
            id,
            svg,
            dim,
            images: [OnceLock::new(), OnceLock::new()],
        }
    }

    fn image(&self, dark: bool) -> Arc<Image> {
        self.images[usize::from(dark)]
            .get_or_init(|| {
                let color = self
                    .svg
                    .split_once(" color=\"")
                    .and_then(|(_, attr)| attr.split('"').next());
                let ink = if dark && (self.dim || color.is_none()) {
                    "#e5e7eb"
                } else {
                    color.unwrap_or("#242830")
                };
                let mut svg = self.svg.replace("currentColor", ink).replacen(
                    "width=\"24\" height=\"24\"",
                    "width=\"72\" height=\"72\"",
                    1,
                );
                if !svg.split('>').next().unwrap_or_default().contains("width=") {
                    svg = svg.replacen("<svg ", "<svg width=\"64\" height=\"64\" ", 1);
                }
                Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
            })
            .clone()
    }
}

include!(concat!(env!("OUT_DIR"), "/technology.rs"));

pub(crate) fn lookup(id: &str, dark: bool) -> Option<Arc<Image>> {
    let id = resolve_alias(id);
    let index = MARKS.binary_search_by_key(&id, |mark| mark.id).ok()?;
    Some(MARKS[index].image(dark))
}

fn resolve_alias(name: &str) -> &str {
    ALIASES
        .binary_search_by_key(&name, |&(alias, _)| alias)
        .map_or(name, |i| ALIASES[i].1)
}

fn version(s: &str) -> bool {
    s.split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn canonical(name: &str) -> &str {
    match name {
        "node" => "nodejs",
        "openjdk" | "eclipse-temurin" | "amazoncorretto" => "java",
        "golang" => "go",
        "docker-ce" | "dockerd" => "docker",
        "kubelet" | "kube-apiserver" => "kubernetes",
        "httpd" | "apache2" => "apache",
        "mysqld" => "mysql",
        "mariadbd" => "mariadb",
        "postgresql" => "postgres",
        "redis-server" | "redis-stack" | "redis-stack-server" => "redis",
        "mongod" | "mongo" => "mongodb",
        "rabbitmq-server" => "rabbitmq",
        "grafana-server" | "grafana-oss" => "grafana",
        "loki" => "grafana-loki",
        "prometheus-server" => "prometheus",
        "clickhouse-server" => "clickhouse",
        "php-fpm" => "php",
        "python3" => "python",
        "minio-server" => "minio",
        "eclipse-mosquitto" => "mosquitto",
        "ssh" | "sshd" => "openssh",
        "apisix" => "apacheapisix",
        "zabbix-server" | "zabbix-agent" => "zabbix",
        "kube-proxy" | "kube-scheduler" | "kube-controller-manager" => "kubernetes",
        "mongos" => "mongodb",
        "memcached-server" => "memcached",
        "redis-sentinel" => "redis",
        _ if name
            .strip_prefix("php")
            .and_then(|s| s.strip_suffix("-fpm"))
            .is_some_and(version) =>
        {
            "php"
        }
        _ if name.strip_prefix("python").is_some_and(version) => "python",
        _ if name.strip_prefix("postgresql-").is_some_and(version) => "postgres",
        _ if name.strip_prefix("tomcat").is_some_and(version) => "tomcat",
        _ => resolve_alias(name),
    }
}

fn mark(name: &str, side: f32, dark: bool) -> Option<gpui::AnyElement> {
    let key = canonical(name);
    if matches!(key, "mysql" | "mariadb" | "postgres" | "redis" | "sqlite") {
        return Some(database_at(key, dark, side));
    }
    Some(
        gpui::img(lookup(key, dark)?)
            .size(px(side))
            .flex_none()
            .into_any_element(),
    )
}

fn image_name(reference: &str) -> Option<&str> {
    let repository = reference.split('@').next()?.rsplit('/').next()?;
    let key = repository.split(':').next()?;
    if key.is_empty() || key == "sha256" {
        return None;
    }
    Some(key)
}

pub(crate) fn container(reference: &str, side: f32, dark: bool) -> Option<gpui::AnyElement> {
    mark(&image_name(reference)?.to_ascii_lowercase(), side, dark)
}

pub(crate) fn service(
    item: &crate::resources::Observed,
    side: f32,
    dark: bool,
) -> Option<gpui::AnyElement> {
    if let Some(image) = item.container_image() {
        return container(image, side, dark);
    }
    let key = match item.kind.as_str() {
        "nginx_site" | "nginx_instance" => "nginx",
        "k8s" => "kubernetes",
        "systemd" => item.name.trim_end_matches(".service").split('@').next()?,
        _ => return None,
    };
    mark(&key.to_ascii_lowercase(), side, dark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_marks_render_visible_pixels_in_both_themes() {
        let renderer = gpui::SvgRenderer::new(Arc::new(()));
        for mark in MARKS.iter() {
            for dark in [false, true] {
                let image = mark.image(dark);
                let parsed = renderer
                    .parse_svg(&image.bytes)
                    .unwrap_or_else(|e| panic!("{}: {e}", mark.id));
                let frame = renderer.render_parsed(&parsed, 0.25_f32).unwrap();
                assert!(
                    frame
                        .as_bytes(0)
                        .unwrap()
                        .chunks_exact(4)
                        .any(|px| px[3] != 0),
                    "empty mark {} dark={dark}",
                    mark.id
                );
            }
        }
    }

    #[test]
    fn catalogue_aliases_are_unambiguous_and_share_the_original_artwork() {
        assert_eq!(MARKS.len(), 803);
        for &(alias, id) in ALIASES {
            assert_eq!(resolve_alias(alias), id);
            assert!(Arc::ptr_eq(
                &lookup(alias, false).unwrap(),
                &lookup(id, false).unwrap()
            ));
        }
        for (key, id) in [
            ("min.io", "minio"),
            ("apache-kafka", "kafka"),
            ("apachemaven", "maven"),
            ("ssh", "openssh"),
            ("php8.2-fpm", "php"),
            ("tomcat10", "tomcat"),
            ("postgresql-16", "postgres"),
            ("python3.11", "python"),
        ] {
            assert_eq!(canonical(key), id);
        }
        for invalid in ["s3", "编程语言", "user/redis", "my-php8.2-fpm", "python."] {
            assert!(lookup(canonical(invalid), false).is_none(), "{invalid}");
        }
    }
    #[test]
    fn technology_artwork_is_local_and_cached() {
        for key in [
            "minio",
            "nodejs",
            "java",
            "kotlin",
            "grafana",
            "prometheus",
            "kubernetes",
            "mongodb",
            "rabbitmq",
            "nginx",
            "docker",
            "openresty",
            "swift",
        ] {
            let image = lookup(key, false).unwrap_or_else(|| panic!("{key}"));
            assert!(Arc::ptr_eq(&image, &lookup(key, false).unwrap()));
            assert!(lookup(key, true).is_some());
        }
        assert!(lookup("file:///private.svg", false).is_none());
    }

    #[test]
    fn image_matching_uses_the_repository_and_not_the_registry_or_tag() {
        for (name, key) in [
            ("reg:5000/project/minio:RELEASE.1", "minio"),
            ("node:22-alpine", "nodejs"),
            ("eclipse-temurin@sha256:ab", "java"),
            ("mongo:7", "mongodb"),
        ] {
            assert_eq!(canonical(image_name(name).unwrap()), key);
        }
        assert!(container("minio/project:java", 16., false).is_none());
        assert!(container("user/private-node:latest", 16., false).is_none());
        assert!(container("sha256:123456", 16., false).is_none());
    }
}
