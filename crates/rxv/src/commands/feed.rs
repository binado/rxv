use clap::Args;
use rxv_core::{Error, Query, validate_category};

use super::interactive::{self, Interactive};
use super::papers::write_list;

/// List the latest announcements in an arXiv category.
///
/// Text output is a table in a terminal or tab-separated ID, title and kind when piped.
#[derive(Debug, Args)]
pub struct FeedArgs {
    /// arXiv category code, such as cs.LG or hep-th.
    #[arg(value_parser = parse_category)]
    category: String,

    /// Print an array of announcements as JSON.
    #[arg(long)]
    json: bool,

    #[command(flatten)]
    interactive: Interactive,
}

fn parse_category(value: &str) -> Result<String, Error> {
    validate_category(value)?;
    Ok(value.to_owned())
}

pub fn run(args: FeedArgs) -> anyhow::Result<()> {
    if args.interactive.requested() {
        return interactive::run(Some(Query::Feed {
            category: args.category,
        }));
    }
    let announcements = crate::service::LocalMetadata.announcements(&args.category)?;
    write_list(
        &announcements,
        args.json,
        ["ID", "Title", "Kind"],
        |entry| [entry.id.as_str(), &entry.title, entry.kind.as_str()],
    )
}
