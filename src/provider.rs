use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::embed::Embedded;
use laravel::foundation::ServiceProvider;
use package_toolkit_for_rust_laravel::translation;

use crate::{NAMESPACE, QueryBuilderConfig};

static LANG: Embedded = laravel::embed!("resources/lang");

/// Registers the package: its settings and the translated `400` messages.
///
/// The settings are checked when the application boots, so an invalid limit or a default page
/// size above the cap stops the app at start-up instead of on the first request.
#[derive(Debug, Clone, Copy, Default)]
pub struct QueryBuilderServiceProvider;

impl ServiceProvider for QueryBuilderServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        package_toolkit_for_rust_laravel::configure(config, env);
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, _app: &mut Registrar) {
        translation::register(NAMESPACE, &LANG);
    }

    // The trait's `boot` is async; the check only reads the configuration.
    #[allow(clippy::unused_async_trait_impl)]
    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config().section::<QueryBuilderConfig>().check()?;
        Ok(())
    }
}
