use std::collections::BTreeSet;
use std::sync::Mutex;

pub(crate) struct DependencySet {
    fixed: BTreeSet<String>,
    templates: Vec<(String, String)>,
}

impl DependencySet {
    const fn new() -> Self {
        Self {
            fixed: BTreeSet::new(),
            templates: Vec::new(),
        }
    }

    fn record_fixed(&mut self, program: &str) {
        self.fixed.insert(program.to_string());
    }

    fn record_template(&mut self, template: &str, current: &str) {
        if !self.templates.iter().any(|(known, _)| known == template) {
            self.templates
                .push((template.to_string(), current.to_string()));
        }
    }

    pub(crate) fn print(&self, name: &str) {
        println!("{name}:");

        if self.fixed.is_empty() && self.templates.is_empty() {
            println!("  (none)");
        }

        for program in &self.fixed {
            println!("  {program}");
        }

        for (template, current) in &self.templates {
            println!("  {template}");
            println!("    current: {current}");
        }

        println!();
    }
}

static MAKE_DEPENDENCIES: Mutex<DependencySet> = Mutex::new(DependencySet::new());
static RUN_DEPENDENCIES: Mutex<DependencySet> = Mutex::new(DependencySet::new());
static CONFIG_DEPENDENCIES: Mutex<DependencySet> = Mutex::new(DependencySet::new());

pub(crate) trait ToolScope {
    fn dependencies() -> &'static Mutex<DependencySet>;

    fn record_fixed(program: &str) {
        Self::dependencies().lock().unwrap().record_fixed(program);
    }

    fn record_template(template: &str, current: &str) {
        Self::dependencies()
            .lock()
            .unwrap()
            .record_template(template, current);
    }
}

pub(crate) struct MakeScope;
pub(crate) struct RunScope;
pub(crate) struct ConfigScope;

impl ToolScope for MakeScope {
    fn dependencies() -> &'static Mutex<DependencySet> {
        &MAKE_DEPENDENCIES
    }
}

impl ToolScope for RunScope {
    fn dependencies() -> &'static Mutex<DependencySet> {
        &RUN_DEPENDENCIES
    }
}

impl ToolScope for ConfigScope {
    fn dependencies() -> &'static Mutex<DependencySet> {
        &CONFIG_DEPENDENCIES
    }
}

pub(crate) fn print_all() {
    MakeScope::dependencies().lock().unwrap().print("make");
    RunScope::dependencies().lock().unwrap().print("run");
    ConfigScope::dependencies().lock().unwrap().print("config");
}

pub(crate) fn expand_template(template: &str, value: &str) -> String {
    template.replace("<arch>", value)
}

macro_rules! cmd {
    ($program:expr) => {{
        let program = $program;
        M::record_fixed(program);
        std::process::Command::new(program)
    }};
    ($template:expr, $value:expr) => {{
        let template = $template;
        let value = $value;
        let template: &str = template.as_ref();
        let current = $crate::deps::expand_template(template, value.as_ref());
        M::record_template(template, &current);
        std::process::Command::new(current)
    }};
}
