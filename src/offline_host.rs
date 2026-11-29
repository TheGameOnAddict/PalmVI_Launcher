use crate::source_edit::SourceEdit;
use std::path::Path;

const HOST: &str = include_str!("../data/palmvi_offline_host.rs");
const MARK: &str = "// PalmVI offline input host";

pub(crate) fn prepare(workspace: &Path) -> Result<Option<SourceEdit>, String> {
    const ENTRY: &str = "let main = unsafe { Arc::new(image).spawn_main(dlls)? };";
    let block = format!(
        "{MARK}\n    #[cfg(windows)]\n    {{\n        mod palmvi_offline_host {{\n{HOST}\n        }}\n        palmvi_offline_host::start(image.base(), image.info().size_of_image as u64, exe);\n    }}\n    "
    );
    SourceEdit::insert(workspace, "apps/victory/src/run.rs", MARK, block, |source| {
        if source.contains("scripthook_host::start") || source.contains("victory_on_title_mapped") {
            return None;
        }
        let (before, after) = source.split_once(ENTRY)?;
        (!after.contains(ENTRY) && before.contains("image.info()") && before.contains("image.base()"))
            .then_some(before.len())
    })
}
