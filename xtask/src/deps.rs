//! 命令模板和静态工具依赖
//!
//! `cmd!` 在调用点注册静态条目，`xtask deps` 直接读取
//! 依赖只表示各 scope 直接调用的外部工具

use std::process::Command;

use anyhow::{Context, Result};

/// 模板占位符和解析函数的绑定
pub(crate) struct Binding {
    /// 模板中的完整占位符，例如 `<arch>`
    pub(crate) name: &'static str,

    /// 占位符的解析函数
    pub(crate) resolve: fn() -> Result<String>,
}

/// 工具依赖的备注形式
#[derive(Clone, Copy)]
pub(crate) enum Note {
    /// 没有备注
    None,

    /// 单行括号备注
    Inline(&'static str),

    /// 多行列表备注
    Block(&'static [&'static str]),
}

/// 构造工具备注
pub(crate) const fn make_note(
    inline: Option<&'static str>,
    block: &'static [&'static str],
) -> Note {
    match inline {
        Some(note) => Note::Inline(note),
        None if block.is_empty() => Note::None,
        None => Note::Block(block),
    }
}

/// 单个外部工具依赖的静态描述
pub(crate) struct ToolSpec {
    /// 归属的命令 scope
    pub(crate) scope: &'static str,

    /// 命令模板
    pub(crate) program: &'static str,

    /// 模板占位符绑定
    pub(crate) bindings: &'static [Binding],

    /// 可选的当前命令解析函数
    pub(crate) current: Option<CurrentFn>,

    /// 平台或安装方面的备注
    pub(crate) note: Note,
}

/// 返回当前命令名的函数
pub(crate) type CurrentFn = fn() -> Result<String>;

/// 链接期收集的工具依赖表
#[linkme::distributed_slice]
pub static TOOLS: [ToolSpec];

impl ToolSpec {
    /// 按模板或当前函数构造命令
    pub(crate) fn command(&self) -> Result<Command> {
        // 含占位符的命令必须解析当前值，固定程序名直接使用
        if self.program.contains('<') {
            return Ok(Command::new(self.current_name()?));
        }
        Ok(Command::new(self.program))
    }

    /// 解析当前命令名
    fn current_name(&self) -> Result<String> {
        // 显式 current 优先，否则渲染模板
        if let Some(current) = self.current {
            return current();
        }
        render_template(self.program, self.bindings)
    }
}

/// 展开模板中的 `<...>` 占位符
pub(crate) fn render_template(template: &str, bindings: &[Binding]) -> Result<String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;

    // 逐段处理占位符，只展开一轮
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('>') else {
            // 不完整的占位符按普通文本保留
            out.push_str(&rest[start..]);
            return Ok(out);
        };

        // 整个 `<...>` 作为绑定名称查找
        let placeholder = &rest[start..start + end + 2];
        let binding = bindings
            .iter()
            .find(|binding| binding.name == placeholder)
            .with_context(|| format!("template placeholder {placeholder} is not bound"))?;
        out.push_str(&(binding.resolve)()?);
        rest = &after[end + 1..];
    }

    out.push_str(rest);
    Ok(out)
}

/// 输出按 scope 分组的直接工具依赖
pub(crate) fn print_all() -> Result<()> {
    // 收集实际出现的 scope，不依赖固定列表
    let mut scopes = Vec::new();
    for tool in TOOLS {
        if !scopes.contains(&tool.scope) {
            scopes.push(tool.scope);
        }
    }
    scopes.sort();

    for scope in scopes {
        println!("{scope}:");
        let mut first = true;

        for tool in TOOLS.iter().filter(|tool| tool.scope == scope) {
            first = false;
            let current = tool
                .current_name()
                .unwrap_or_else(|err| format!("<unavailable: {err:#}>"));
            match tool.note {
                Note::Inline(note) => println!("  {} ({note})", tool.program),
                Note::Block(notes) => {
                    println!("  {}", tool.program);
                    for note in notes {
                        println!("    - {note}");
                    }

                    println!();
                    println!("    current: {current}");
                }
                Note::None => {
                    if tool.program.contains('<') || tool.current.is_some() {
                        println!("  {}", tool.program);
                        println!("    current: {current}");
                    } else {
                        println!("  {current}");
                    }
                }
            }
        }
        if first {
            println!("  (none)");
        }

        println!();
    }
    Ok(())
}

/// 构造命令并登记静态工具依赖
macro_rules! cmd {
    (
        $scope:literal,
        $program:literal
        $(, $name:literal = $resolver:expr)*
        $(, current = $current:expr)?
        $(, note = $note:literal)?
        $(, notes = $notes:expr)?
        $(,)?
    ) => {{
        #[linkme::distributed_slice(crate::deps::TOOLS)]
        #[allow(unused_mut, unused_assignments)]
        static TOOL: $crate::deps::ToolSpec = $crate::deps::ToolSpec {
            scope: $scope,
            program: $program,
            bindings: &[
                $(
                    $crate::deps::Binding {
                        name: $name,
                        resolve: $resolver,
                    }
                ),*
            ],
            current: {
                let mut value = None;
                $(value = Some($current as $crate::deps::CurrentFn);)?
                value
            },
            note: {
                let mut inline = None;
                $(inline = Some($note);)?
                let mut block: &'static [&'static str] = &[];
                $(block = &$notes;)?
                $crate::deps::make_note(inline, block)
            },
        };
        $crate::deps::ToolSpec::command(&TOOL)
    }};
}
