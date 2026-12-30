use std::error::Error;
use std::fs;
use std::io;
use std::path::PathBuf;

use kestrel::Module;

fn main() -> Result<(), Box<dyn Error>> {
    let directory = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "expected benchmark directory")
        })?;
    let mut modules = fs::read_dir(directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    modules.retain(|path| path.extension().is_some_and(|extension| extension == "kbc"));
    modules.sort();

    for path in modules {
        let bytes = fs::read(&path)?;
        let mut module = Module::parse(&bytes)?;
        let result = module.run()?.r0;
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid KBC filename"))?;
        println!("{name}\t{result:016x}");
    }

    Ok(())
}
