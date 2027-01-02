//! The grammars this crate can parse, how a language is detected (path,
//! LSP language id, markdown fence name), and the built-in highlight query
//! each one runs.
//!
//! Every language is behind its own cargo feature (all on by default), so
//! [`SyntaxLanguage`] only has the variants whose grammar is compiled in and
//! is `#[non_exhaustive]`: a consumer's `match` must carry a wildcard arm.

#[cfg(feature = "sql")]
use std::sync::OnceLock;

use tree_sitter::Language;

/// A language this crate has a tree-sitter grammar and highlight query for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SyntaxLanguage {
    #[cfg(feature = "rust")]
    Rust,
    #[cfg(feature = "python")]
    Python,
    #[cfg(feature = "javascript")]
    JavaScript,
    #[cfg(feature = "go")]
    Go,
    #[cfg(feature = "cpp")]
    Cpp,
    #[cfg(feature = "c")]
    C,
    #[cfg(feature = "typescript")]
    TypeScript,
    #[cfg(feature = "typescript")]
    TypeScriptReact,
    #[cfg(feature = "html")]
    Html,
    #[cfg(feature = "css")]
    Css,
    #[cfg(feature = "json")]
    Json,
    #[cfg(feature = "bash")]
    Bash,
    #[cfg(feature = "ruby")]
    Ruby,
    #[cfg(feature = "c-sharp")]
    CSharp,
    #[cfg(feature = "java")]
    Java,
    #[cfg(feature = "toml")]
    Toml,
    #[cfg(feature = "yaml")]
    Yaml,
    #[cfg(feature = "latex")]
    Latex,
    #[cfg(feature = "lua")]
    Lua,
    #[cfg(feature = "markdown")]
    Markdown,
    #[cfg(feature = "sql")]
    Sql,
}

/// How a language is recognised: its LSP language ids (the first is
/// canonical), markdown fence names, and file extensions (without the dot).
struct LanguageNames {
    language_ids: &'static [&'static str],
    fence_names: &'static [&'static str],
    extensions: &'static [&'static str],
}

impl SyntaxLanguage {
    /// Every language compiled into this build, in declaration order.
    pub const ALL: &'static [SyntaxLanguage] = &[
        #[cfg(feature = "rust")]
        Self::Rust,
        #[cfg(feature = "python")]
        Self::Python,
        #[cfg(feature = "javascript")]
        Self::JavaScript,
        #[cfg(feature = "go")]
        Self::Go,
        #[cfg(feature = "cpp")]
        Self::Cpp,
        #[cfg(feature = "c")]
        Self::C,
        #[cfg(feature = "typescript")]
        Self::TypeScript,
        #[cfg(feature = "typescript")]
        Self::TypeScriptReact,
        #[cfg(feature = "html")]
        Self::Html,
        #[cfg(feature = "css")]
        Self::Css,
        #[cfg(feature = "json")]
        Self::Json,
        #[cfg(feature = "bash")]
        Self::Bash,
        #[cfg(feature = "ruby")]
        Self::Ruby,
        #[cfg(feature = "c-sharp")]
        Self::CSharp,
        #[cfg(feature = "java")]
        Self::Java,
        #[cfg(feature = "toml")]
        Self::Toml,
        #[cfg(feature = "yaml")]
        Self::Yaml,
        #[cfg(feature = "latex")]
        Self::Latex,
        #[cfg(feature = "lua")]
        Self::Lua,
        #[cfg(feature = "markdown")]
        Self::Markdown,
        #[cfg(feature = "sql")]
        Self::Sql,
    ];

    fn names(&self) -> LanguageNames {
        let (language_ids, fence_names, extensions): (
            &'static [&'static str],
            &'static [&'static str],
            &'static [&'static str],
        ) = match *self {
            #[cfg(feature = "rust")]
            Self::Rust => (&["rust"], &["rust", "rs"], &["rs"]),
            #[cfg(feature = "python")]
            Self::Python => (&["python"], &["python", "py"], &["py", "pyw"]),
            #[cfg(feature = "javascript")]
            Self::JavaScript => (
                &["javascript", "javascriptreact"],
                &["javascript", "js", "jsx"],
                &["js", "jsx", "mjs", "cjs"],
            ),
            #[cfg(feature = "typescript")]
            Self::TypeScript => (&["typescript"], &["typescript", "ts"], &["ts"]),
            #[cfg(feature = "typescript")]
            Self::TypeScriptReact => (&["typescriptreact"], &["tsx"], &["tsx"]),
            #[cfg(feature = "go")]
            Self::Go => (&["go"], &["go", "golang"], &["go"]),
            #[cfg(feature = "c")]
            Self::C => (&["c"], &["c"], &["c", "h"]),
            #[cfg(feature = "cpp")]
            Self::Cpp => (
                &["cpp"],
                &["cpp", "c++", "cxx", "cc"],
                &["cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx"],
            ),
            #[cfg(feature = "c-sharp")]
            Self::CSharp => (&["csharp"], &["csharp", "c#", "cs"], &["cs"]),
            #[cfg(feature = "java")]
            Self::Java => (&["java"], &["java"], &["java"]),
            #[cfg(feature = "ruby")]
            Self::Ruby => (&["ruby"], &["ruby", "rb"], &["rb"]),
            #[cfg(feature = "lua")]
            Self::Lua => (&["lua"], &["lua"], &["lua"]),
            #[cfg(feature = "bash")]
            Self::Bash => (
                &["shellscript"],
                &["bash", "sh", "shell", "zsh"],
                &["sh", "bash", "zsh"],
            ),
            #[cfg(feature = "json")]
            Self::Json => (&["json"], &["json", "jsonc"], &["json", "jsonc"]),
            #[cfg(feature = "toml")]
            Self::Toml => (&["toml"], &["toml"], &["toml"]),
            #[cfg(feature = "yaml")]
            Self::Yaml => (&["yaml"], &["yaml", "yml"], &["yaml", "yml"]),
            #[cfg(feature = "html")]
            Self::Html => (&["html"], &["html", "htm"], &["html", "htm"]),
            #[cfg(feature = "css")]
            Self::Css => (&["css"], &["css"], &["css"]),
            #[cfg(feature = "markdown")]
            Self::Markdown => (
                &["markdown"],
                &["markdown", "md"],
                &["md", "markdown", "mdx"],
            ),
            #[cfg(feature = "latex")]
            Self::Latex => (
                &["latex", "bibtex"],
                &["latex", "tex"],
                &["tex", "bib", "cls", "sty", "dtx", "ltx"],
            ),
            #[cfg(feature = "sql")]
            Self::Sql => (
                &["sql"],
                &["sql", "postgresql", "psql", "mysql", "sqlite"],
                &["sql"],
            ),
        };
        LanguageNames {
            language_ids,
            fence_names,
            extensions,
        }
    }

    /// Map an LSP language identifier (e.g. "rust", "python") to a SyntaxLanguage.
    pub fn from_language_id(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|lang| lang.names().language_ids.contains(&id))
    }

    /// Return the LSP language ID for this language.
    pub fn language_id(&self) -> &'static str {
        self.names().language_ids[0]
    }

    /// Detect language from file extension (case-insensitive).
    pub fn from_path(path: &str) -> Option<Self> {
        let path_lower = path.to_lowercase();
        let (_, ext) = path_lower.rsplit_once('.')?;
        Self::ALL
            .iter()
            .copied()
            .find(|lang| lang.names().extensions.contains(&ext))
    }

    /// Map a markdown fence language tag (e.g. "rust", "python", "js") to a
    /// `SyntaxLanguage`.  Used for syntax-highlighting code blocks in hover
    /// popups and markdown previews.
    pub fn from_name(name: &str) -> Option<Self> {
        let lower = name.to_lowercase();
        Self::ALL
            .iter()
            .copied()
            .find(|lang| lang.names().fence_names.contains(&lower.as_str()))
    }

    /// The tree-sitter grammar for this language.
    pub fn ts_language(&self) -> Language {
        match *self {
            #[cfg(feature = "rust")]
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            #[cfg(feature = "python")]
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            #[cfg(feature = "javascript")]
            Self::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            #[cfg(feature = "go")]
            Self::Go => tree_sitter_go::LANGUAGE.into(),
            #[cfg(feature = "cpp")]
            Self::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            #[cfg(feature = "c")]
            Self::C => tree_sitter_c::LANGUAGE.into(),
            #[cfg(feature = "typescript")]
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            #[cfg(feature = "typescript")]
            Self::TypeScriptReact => tree_sitter_typescript::LANGUAGE_TSX.into(),
            #[cfg(feature = "html")]
            Self::Html => tree_sitter_html::LANGUAGE.into(),
            #[cfg(feature = "css")]
            Self::Css => tree_sitter_css::LANGUAGE.into(),
            #[cfg(feature = "json")]
            Self::Json => tree_sitter_json::LANGUAGE.into(),
            #[cfg(feature = "bash")]
            Self::Bash => tree_sitter_bash::LANGUAGE.into(),
            #[cfg(feature = "ruby")]
            Self::Ruby => tree_sitter_ruby::LANGUAGE.into(),
            #[cfg(feature = "c-sharp")]
            Self::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            #[cfg(feature = "java")]
            Self::Java => tree_sitter_java::LANGUAGE.into(),
            #[cfg(feature = "toml")]
            Self::Toml => tree_sitter_toml_ng::LANGUAGE.into(),
            #[cfg(feature = "yaml")]
            Self::Yaml => tree_sitter_yaml::LANGUAGE.into(),
            #[cfg(feature = "latex")]
            Self::Latex => codebook_tree_sitter_latex::LANGUAGE.into(),
            #[cfg(feature = "lua")]
            Self::Lua => tree_sitter_lua::LANGUAGE.into(),
            #[cfg(feature = "markdown")]
            Self::Markdown => tree_sitter_md::LANGUAGE.into(),
            #[cfg(feature = "sql")]
            Self::Sql => tree_sitter_sequel::LANGUAGE.into(),
        }
    }

    /// Node kinds that wrap each top-level construct without naming it
    /// (SQL's `statement` around a `create_table`): outline views look
    /// through them to the construct inside.
    pub(crate) fn top_level_wrapper_kinds(&self) -> &'static [&'static str] {
        #[allow(unreachable_patterns)]
        match *self {
            #[cfg(feature = "sql")]
            Self::Sql => &["statement"],
            _ => &[],
        }
    }

    /// The tree-sitter node kinds that open a named scope (function, class,
    /// module, …) — what breadcrumbs and outline views walk.
    pub(crate) fn scope_kinds(&self) -> &'static [&'static str] {
        #[allow(unreachable_patterns)]
        match *self {
            #[cfg(feature = "rust")]
            Self::Rust => &[
                "mod_item",
                "function_item",
                "impl_item",
                "struct_item",
                "enum_item",
                "trait_item",
            ],
            #[cfg(feature = "python")]
            Self::Python => &["class_definition", "function_definition"],
            #[cfg(feature = "javascript")]
            Self::JavaScript => &[
                "class_declaration",
                "function_declaration",
                "method_definition",
            ],
            #[cfg(feature = "typescript")]
            Self::TypeScript | Self::TypeScriptReact => &[
                "class_declaration",
                "function_declaration",
                "method_definition",
                "interface_declaration",
            ],
            #[cfg(feature = "go")]
            Self::Go => &[
                "function_declaration",
                "method_declaration",
                "type_declaration",
            ],
            #[cfg(feature = "cpp")]
            Self::Cpp => &[
                "function_definition",
                "struct_specifier",
                "class_specifier",
                "namespace_definition",
            ],
            #[cfg(feature = "c")]
            Self::C => &["function_definition", "struct_specifier"],
            #[cfg(feature = "java")]
            Self::Java => &[
                "class_declaration",
                "method_declaration",
                "interface_declaration",
            ],
            #[cfg(feature = "c-sharp")]
            Self::CSharp => &[
                "class_declaration",
                "method_declaration",
                "interface_declaration",
                "namespace_declaration",
            ],
            #[cfg(feature = "ruby")]
            Self::Ruby => &["class", "module", "method", "singleton_method"],
            #[cfg(feature = "latex")]
            Self::Latex => &[
                "generic_environment",
                "section",
                "chapter",
                "subsection",
                "subsubsection",
            ],
            #[cfg(feature = "lua")]
            Self::Lua => &["function_declaration", "function_definition"],
            #[cfg(feature = "markdown")]
            Self::Markdown => &["atx_heading", "setext_heading", "section"],
            #[cfg(feature = "sql")]
            Self::Sql => &[
                "create_table",
                "create_view",
                "create_materialized_view",
                "create_function",
            ],
            _ => &[],
        }
    }

    /// Tree-sitter node kinds [`Syntax::fold_range_at`] treats as a
    /// foldable container, each paired with whether the node's own last
    /// source line is a dedicated closing delimiter that should stay
    /// visible once the fold closes (`true`, e.g. a brace alone on its own
    /// line) rather than be swallowed into the hidden body along with
    /// everything else (`false`, e.g. Python's colon-indented block, which
    /// has no delimiter line of its own).
    ///
    /// A node's own `start_position.row` becomes the fold's header line in
    /// both cases — true for every kind listed here: a brace-style
    /// container opens on the same line as its header (`fn f() {`), and a
    /// colon-style one (`function_definition`, `class_definition`) *is*
    /// the header statement itself, so its own start already is the header
    /// row.
    pub(crate) fn fold_node_kinds(&self) -> &'static [(&'static str, bool)] {
        #[allow(unreachable_patterns)]
        match *self {
            #[cfg(feature = "rust")]
            Self::Rust => &[
                ("block", true),
                ("declaration_list", true),
                ("field_declaration_list", true),
                ("enum_variant_list", true),
                ("block_comment", true),
            ],
            #[cfg(feature = "python")]
            Self::Python => &[
                ("function_definition", false),
                ("class_definition", false),
                ("string", false),
            ],
            #[cfg(feature = "json")]
            Self::Json => &[("object", true), ("array", true)],
            #[cfg(feature = "markdown")]
            Self::Markdown => &[("section", false), ("fenced_code_block", true)],
            _ => &[],
        }
    }

    /// Tree-sitter node kinds [`Syntax::indent_depths`] treats as one
    /// indent level: a container that opens on one line and, for
    /// anything nested inside it, closes on a later one — a brace/bracket
    /// block, a JSON object/array, an HTML element's open-to-close-tag
    /// span. A language with no entry here (including one whose
    /// indentation isn't container-nested at all, like Python/YAML —
    /// see [`Self::preserves_indent_depth`]) always falls back to
    /// [`Syntax::indent_depths`]'s own bracket heuristic.
    ///
    /// Deliberately its own table rather than reusing
    /// [`Self::fold_node_kinds`]: the two overlap (both name "one level
    /// of nesting") but don't coincide — HTML's `element` nests deeply
    /// enough to be worth indenting through without yet having a fold
    /// button of its own, and `block_comment`
    /// ([`Self::fold_node_kinds`]'s own entry for Rust) is content to
    /// leave untouched, never a level to indent *into*.
    pub(crate) fn indent_node_kinds(&self) -> &'static [&'static str] {
        #[allow(unreachable_patterns)]
        match *self {
            #[cfg(feature = "rust")]
            Self::Rust => &[
                "block",
                "declaration_list",
                "field_declaration_list",
                "enum_variant_list",
                "match_block",
                "field_initializer_list",
                "arguments",
                "parameters",
                "token_tree",
                "use_list",
            ],
            #[cfg(feature = "javascript")]
            Self::JavaScript => &[
                "statement_block",
                "object",
                "array",
                "class_body",
                "switch_body",
                "arguments",
                "formal_parameters",
            ],
            #[cfg(feature = "typescript")]
            Self::TypeScript => &[
                "statement_block",
                "object",
                "array",
                "class_body",
                "switch_body",
                "arguments",
                "formal_parameters",
            ],
            #[cfg(feature = "typescript")]
            Self::TypeScriptReact => &[
                "statement_block",
                "object",
                "array",
                "class_body",
                "switch_body",
                "arguments",
                "formal_parameters",
            ],
            #[cfg(feature = "c")]
            Self::C => &[
                "compound_statement",
                "initializer_list",
                "field_declaration_list",
                "enumerator_list",
            ],
            #[cfg(feature = "cpp")]
            Self::Cpp => &[
                "compound_statement",
                "field_declaration_list",
                "initializer_list",
                "enumerator_list",
            ],
            #[cfg(feature = "json")]
            Self::Json => &["object", "array"],
            #[cfg(feature = "html")]
            Self::Html => &["element"],
            _ => &[],
        }
    }

    /// Whether this language's own indentation is meaningful — re-indenting
    /// must never change how deeply a line is nested, only normalise which
    /// characters (tabs/spaces) express that depth. Python and YAML: both
    /// use leading whitespace itself to mark block/mapping structure, so
    /// changing a line's indent *width* would change the program/document,
    /// not just how it looks (`:h indent-python` has the same caveat —
    /// vim's own `=` ships no built-in Python indenter either). A language
    /// without delimiter-free, whitespace-carries-structure blocks returns
    /// `false` here unconditionally; [`Self::indent_node_kinds`] (or the
    /// bracket fallback) decides its depth instead.
    pub(crate) fn preserves_indent_depth(&self) -> bool {
        match *self {
            #[cfg(feature = "python")]
            Self::Python => true,
            #[cfg(feature = "yaml")]
            Self::Yaml => true,
            _ => false,
        }
    }

    /// The built-in highlight query: captures are theme-scope names
    /// (`keyword`, `string`, `function.call`, …), never colours.
    pub fn query_source(&self) -> &'static str {
        match *self {
            #[cfg(feature = "rust")]
            Self::Rust => "
                (function_item name: (identifier) @function)
                (call_expression function: (identifier) @function.call)
                (call_expression function: (field_expression field: (field_identifier) @method.call))
                (call_expression function: (scoped_identifier name: (identifier) @function.call))
                (macro_invocation macro: (identifier) @macro)
                (macro_invocation macro: (scoped_identifier name: (identifier) @macro))
                (macro_definition name: (identifier) @macro)
                (type_identifier) @type
                (primitive_type) @type
                (scoped_type_identifier name: (type_identifier) @type)
                (string_literal) @string
                (raw_string_literal) @string
                (char_literal) @string
                (integer_literal) @number
                (float_literal) @number
                (boolean_literal) @boolean
                (line_comment) @comment
                (block_comment) @comment
                (attribute_item) @attribute
                (inner_attribute_item) @attribute
                (lifetime (identifier) @lifetime)
                (mod_item name: (identifier) @module)
                (scoped_identifier path: (identifier) @module)
                (field_expression field: (field_identifier) @property)
                (field_declaration name: (field_identifier) @property)
                (shorthand_field_initializer (identifier) @property)
                (parameter pattern: (identifier) @parameter)
                (self) @variable
                (mutable_specifier) @keyword
                (escape_sequence) @escape
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\";\" \",\" \"::\" \".\"] @punctuation.delimiter
                [\"=\" \"+=\" \"-=\" \"*=\" \"/=\" \"==\" \"!=\" \"<\" \">\" \"<=\" \">=\" \"&&\" \"||\" \"!\" \"&\" \"|\" \"^\" \"+\" \"-\" \"*\" \"/\" \"%\" \"..\" \"?\" ] @operator
                [\"->\" \"=>\"] @operator
                [
                  \"fn\" \"struct\" \"enum\" \"impl\" \"pub\" \"use\" \"mod\" \"let\"
                  \"const\" \"static\" \"trait\" \"where\" \"type\" \"as\" \"dyn\"
                  \"async\" \"await\" \"move\" \"ref\" \"unsafe\" \"extern\"
                ] @keyword
                [
                  \"if\" \"else\" \"match\" \"for\" \"while\" \"loop\" \"return\"
                  \"in\" \"break\" \"continue\" \"yield\"
                ] @keyword.control
            ",
            #[cfg(feature = "python")]
            Self::Python => "
                (function_definition name: (identifier) @function)
                (class_definition name: (identifier) @type)
                (call function: (identifier) @function.call)
                (call function: (attribute attribute: (identifier) @method.call))
                (string) @string
                (integer) @number
                (float) @number
                (true) @boolean
                (false) @boolean
                (none) @constant
                (comment) @comment
                (decorator) @attribute
                (escape_sequence) @escape
                (attribute attribute: (identifier) @property)
                (parameters (identifier) @parameter)
                (default_parameter name: (identifier) @parameter)
                (typed_parameter (identifier) @parameter)
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \":\" \";\"] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"//\" \"%\" \"**\" \"==\" \"!=\" \"<\" \">\" \"<=\" \">=\" \"+=\" \"-=\" \"*=\" \"/=\"] @operator
                [\"and\" \"or\" \"not\" \"in\" \"is\"] @operator
                [\"def\" \"class\" \"import\" \"from\" \"as\" \"with\" \"lambda\"
                  \"async\" \"await\" \"global\" \"nonlocal\" \"del\" \"assert\"
                ] @keyword
                [\"if\" \"elif\" \"else\" \"for\" \"while\" \"return\" \"try\" \"except\"
                  \"finally\" \"pass\" \"break\" \"continue\" \"raise\" \"yield\"
                ] @keyword.control
            ",
            #[cfg(feature = "javascript")]
            Self::JavaScript => "
                (function_declaration name: (identifier) @function)
                (method_definition name: (property_identifier) @function)
                (call_expression function: (identifier) @function.call)
                (call_expression function: (member_expression property: (property_identifier) @method.call))
                (class_declaration name: (identifier) @type)
                (string) @string
                (template_string) @string
                (number) @number
                (true) @boolean
                (false) @boolean
                (null) @constant
                (comment) @comment
                (regex) @string
                (member_expression property: (property_identifier) @property)
                (pair key: (property_identifier) @property)
                (shorthand_property_identifier) @property
                (formal_parameters (identifier) @parameter)
                (escape_sequence) @escape
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \";\" \":\"] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"===\" \"!=\" \"!==\" \"<\" \">\" \"<=\" \">=\" \"&&\" \"||\" \"!\" \"+=\" \"-=\" \"*=\" \"/=\"] @operator
                [\"=>\" \"...\" \"??\" \"instanceof\" \"typeof\"] @operator
                (this) @variable
                [\"function\" \"class\" \"const\" \"let\" \"var\" \"new\" \"async\" \"await\"
                  \"import\" \"export\" \"from\" \"default\" \"void\" \"delete\" \"of\" \"in\"
                ] @keyword
                [\"if\" \"else\" \"for\" \"while\" \"do\" \"return\" \"try\" \"catch\" \"finally\"
                  \"throw\" \"break\" \"continue\" \"switch\" \"case\" \"yield\"
                ] @keyword.control
            ",
            #[cfg(feature = "go")]
            Self::Go => "
                (function_declaration name: (identifier) @function)
                (method_declaration name: (field_identifier) @function)
                (call_expression function: (identifier) @function.call)
                (call_expression function: (selector_expression field: (field_identifier) @method.call))
                (type_declaration (type_spec name: (type_identifier) @type))
                (type_identifier) @type
                (interpreted_string_literal) @string
                (raw_string_literal) @string
                (rune_literal) @string
                (int_literal) @number
                (float_literal) @number
                (imaginary_literal) @number
                (true) @boolean
                (false) @boolean
                (nil) @constant
                (comment) @comment
                (selector_expression field: (field_identifier) @property)
                (field_declaration name: (field_identifier) @property)
                (package_identifier) @module
                (parameter_declaration name: (identifier) @parameter)
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \";\" \":\"] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"!=\" \"<\" \">\" \"<=\" \">=\" \"&&\" \"||\" \"!\" \"&\" \"|\" \"^\" \":=\" \"+=\" \"-=\" \"<-\"] @operator
                [\"func\" \"package\" \"import\" \"type\" \"struct\" \"interface\"
                  \"go\" \"defer\" \"var\" \"const\" \"chan\" \"map\"
                ] @keyword
                [\"if\" \"else\" \"for\" \"range\" \"return\" \"switch\" \"case\" \"default\"
                  \"break\" \"continue\" \"fallthrough\" \"select\"
                ] @keyword.control
            ",
            #[cfg(feature = "cpp")]
            Self::Cpp => "
                (function_definition declarator: (function_declarator declarator: (identifier) @function))
                (declaration declarator: (function_declarator declarator: (identifier) @function))
                (call_expression function: (identifier) @function.call)
                (call_expression function: (field_expression field: (field_identifier) @method.call))
                (class_specifier name: (type_identifier) @type)
                (struct_specifier name: (type_identifier) @type)
                (type_identifier) @type
                (primitive_type) @type
                (namespace_identifier) @module
                (string_literal) @string
                (char_literal) @string
                (raw_string_literal) @string
                (number_literal) @number
                (true) @boolean
                (false) @boolean
                (null) @constant
                (comment) @comment
                (field_expression field: (field_identifier) @property)
                (field_declaration declarator: (field_identifier) @property)
                (parameter_declaration declarator: (identifier) @parameter)
                (preproc_include) @macro
                (preproc_def name: (identifier) @macro)
                (preproc_function_def name: (identifier) @macro)
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \";\" \":\" \"::\" \"->\" ] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"!=\" \"<\" \">\" \"<=\" \">=\" \"&&\" \"||\" \"!\" \"&\" \"|\" \"^\" \"+=\" \"-=\"] @operator
                [\"++\" \"--\"] @operator
                [\"class\" \"struct\" \"enum\" \"namespace\" \"public\" \"private\" \"protected\"
                  \"virtual\" \"static\" \"const\" \"template\" \"typename\" \"using\" \"new\" \"delete\"
                  \"constexpr\" \"noexcept\" \"override\" \"final\" \"explicit\"
                  \"inline\" \"volatile\" \"extern\"
                ] @keyword
                [\"if\" \"else\" \"for\" \"while\" \"do\" \"return\" \"break\" \"continue\"
                  \"switch\" \"case\" \"default\" \"try\" \"catch\" \"throw\"
                ] @keyword.control
            ",
            #[cfg(feature = "c")]
            Self::C => "
                (function_definition declarator: (function_declarator declarator: (identifier) @function))
                (declaration declarator: (function_declarator declarator: (identifier) @function))
                (call_expression function: (identifier) @function.call)
                (struct_specifier name: (type_identifier) @type)
                (enum_specifier name: (type_identifier) @type)
                (type_identifier) @type
                (primitive_type) @type
                (string_literal) @string
                (char_literal) @string
                (number_literal) @number
                (true) @boolean
                (false) @boolean
                (null) @constant
                (comment) @comment
                (field_expression field: (field_identifier) @property)
                (field_declaration declarator: (field_identifier) @property)
                (parameter_declaration declarator: (identifier) @parameter)
                (preproc_include) @macro
                (preproc_def name: (identifier) @macro)
                (preproc_function_def name: (identifier) @macro)
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \";\" \":\"] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"!=\" \"<\" \">\" \"<=\" \">=\" \"&&\" \"||\" \"!\" \"&\" \"|\" \"^\" \"+=\" \"-=\"] @operator
                [\"->\" \"++\" \"--\"] @operator
                [\"struct\" \"enum\" \"typedef\" \"static\" \"const\" \"sizeof\"
                  \"extern\" \"inline\" \"volatile\" \"unsigned\" \"signed\" \"union\"
                ] @keyword
                [\"if\" \"else\" \"for\" \"while\" \"do\" \"return\" \"break\" \"continue\"
                  \"switch\" \"case\" \"default\" \"goto\"
                ] @keyword.control
            ",
            #[cfg(feature = "typescript")]
            Self::TypeScript | Self::TypeScriptReact => "
                (function_declaration name: (identifier) @function)
                (method_definition name: (property_identifier) @function)
                (call_expression function: (identifier) @function.call)
                (call_expression function: (member_expression property: (property_identifier) @method.call))
                (class_declaration name: (type_identifier) @type)
                (interface_declaration name: (type_identifier) @type)
                (type_alias_declaration name: (type_identifier) @type)
                (type_identifier) @type
                (string) @string
                (template_string) @string
                (number) @number
                (comment) @comment
                (member_expression property: (property_identifier) @property)
                (pair key: (property_identifier) @property)
                (shorthand_property_identifier) @property
                (required_parameter pattern: (identifier) @parameter)
                (optional_parameter pattern: (identifier) @parameter)
                (escape_sequence) @escape
                (this) @variable
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \";\" \":\"] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"===\" \"!=\" \"!==\" \"<\" \">\" \"<=\" \">=\" \"&&\" \"||\" \"!\" \"+=\" \"-=\" \"*=\" \"/=\"] @operator
                [\"=>\" \"...\" \"??\" \"instanceof\" \"typeof\"] @operator
                [\"function\" \"class\" \"interface\" \"type\" \"const\" \"let\" \"var\"
                  \"new\" \"async\" \"await\" \"import\" \"export\" \"from\" \"default\"
                  \"as\" \"extends\" \"implements\" \"void\" \"delete\" \"of\" \"in\"
                  \"declare\" \"enum\" \"namespace\" \"readonly\" \"abstract\" \"override\"
                ] @keyword
                [\"if\" \"else\" \"for\" \"while\" \"do\" \"return\" \"try\" \"catch\" \"finally\"
                  \"throw\" \"break\" \"continue\" \"switch\" \"case\" \"yield\"
                ] @keyword.control
            ",
            #[cfg(feature = "css")]
            Self::Css => "
                (tag_name) @function
                (class_selector) @type
                (id_selector) @type
                (property_name) @property
                (string_value) @string
                (color_value) @number
                (integer_value) @number
                (float_value) @number
                (plain_value) @variable
                (comment) @comment
                [\"{\" \"}\" \"(\" \")\" \"[\" \"]\"] @punctuation.bracket
                [\";\" \":\" \",\"] @punctuation.delimiter
                (important) @keyword
            ",
            #[cfg(feature = "json")]
            Self::Json => "
                (pair key: (string) @property)
                (string) @string
                (number) @number
                (true) @boolean
                (false) @boolean
                (null) @constant
                [\"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \":\"] @punctuation.delimiter
            ",
            #[cfg(feature = "bash")]
            Self::Bash => "
                (function_definition name: (word) @function)
                (command_name (word) @function.call)
                (string) @string
                (raw_string) @string
                (number) @number
                (comment) @comment
                (variable_name) @variable
                (simple_expansion) @variable
                (expansion) @variable
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\" \"((\" \"))\" \"[[\" \"]]\"] @punctuation.bracket
                [\";\" \";;\" \"|\" \"||\" \"&&\" \"&\"] @punctuation.delimiter
                [\"=\" \"==\" \"!=\"] @operator
                [\">\" \">>\" \"<\" \"<<\"] @operator
                [\"function\" \"local\" \"export\" \"unset\" \"declare\"] @keyword
                [\"if\" \"then\" \"else\" \"elif\" \"fi\" \"for\" \"while\" \"do\" \"done\"
                  \"case\" \"esac\" \"in\" \"select\" \"until\"
                ] @keyword.control
            ",
            #[cfg(feature = "ruby")]
            Self::Ruby => "
                (method name: (identifier) @function)
                (call method: (identifier) @method.call)
                (class name: (constant) @type)
                (constant) @type
                (string) @string
                (integer) @number
                (float) @number
                (nil) @constant
                (true) @boolean
                (false) @boolean
                (self) @variable
                (comment) @comment
                (simple_symbol) @string
                (escape_sequence) @escape
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \";\" \":\"] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"!=\" \"<\" \">\" \"<=\" \">=\" \"&&\" \"||\" \"!\"] @operator
                [\"and\" \"or\" \"not\"] @operator
                [\"def\" \"end\" \"class\" \"module\"] @keyword
                [\"if\" \"else\" \"elsif\" \"unless\" \"while\" \"until\" \"for\" \"do\"
                  \"return\" \"begin\" \"rescue\" \"ensure\" \"yield\" \"break\" \"next\"
                ] @keyword.control
            ",
            #[cfg(feature = "c-sharp")]
            Self::CSharp => "
                (method_declaration name: (identifier) @function)
                (constructor_declaration name: (identifier) @function)
                (local_function_statement name: (identifier) @function)
                (invocation_expression function: (identifier) @function)
                (class_declaration name: (identifier) @type)
                (interface_declaration name: (identifier) @type)
                (struct_declaration name: (identifier) @type)
                (enum_declaration name: (identifier) @type)
                (delegate_declaration name: (identifier) @type)
                (generic_name (identifier) @type)
                (implicit_type) @keyword

                (variable_declaration type: (identifier) @type)
                (parameter type: (identifier) @type)
                (object_creation_expression type: (identifier) @type)
                (property_declaration type: (identifier) @type)
                (event_declaration type: (identifier) @type)
                (cast_expression type: (identifier) @type)
                (foreach_statement type: (identifier) @type)
                (catch_declaration type: (identifier) @type)
                (base_list (identifier) @type)

                (using_directive (identifier) @type)
                (using_directive (qualified_name) @type)
                (namespace_declaration name: (identifier) @type)
                (namespace_declaration name: (qualified_name) @type)
                (file_scoped_namespace_declaration name: (identifier) @type)
                (file_scoped_namespace_declaration name: (qualified_name) @type)

                (string_literal) @string
                (verbatim_string_literal) @string
                (interpolated_string_expression) @string
                (character_literal) @string
                (integer_literal) @number
                (real_literal) @number
                (comment) @comment
                (member_access_expression name: (identifier) @variable)
                (attribute name: (identifier) @function)
                [\"class\" \"interface\" \"struct\" \"namespace\" \"using\"
                  \"public\" \"private\" \"protected\" \"internal\" \"static\"
                  \"new\" \"override\" \"virtual\" \"abstract\" \"sealed\"
                  \"async\" \"await\" \"readonly\" \"const\" \"base\" \"this\"
                  \"enum\" \"delegate\" \"event\" \"get\" \"set\"
                  \"in\" \"out\" \"ref\" \"params\" \"is\" \"as\" \"typeof\" \"partial\"
                ] @keyword
                [\"if\" \"else\" \"for\" \"foreach\" \"while\" \"do\" \"return\"
                  \"throw\" \"try\" \"catch\" \"finally\" \"switch\" \"case\" \"default\"
                  \"break\" \"continue\"
                ] @keyword.control
                (boolean_literal) @boolean
                (null_literal) @constant
                (predefined_type) @type
                (escape_sequence) @escape
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \";\" \":\"] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"!=\" \"<\" \">\" \"<=\" \">=\" \"&&\" \"||\" \"!\" \"&\" \"|\" \"^\" \"+=\" \"-=\" \"*=\" \"/=\"] @operator
                [\"++\" \"--\"] @operator
            ",
            #[cfg(feature = "java")]
            Self::Java => "
                (method_declaration name: (identifier) @function)
                (method_invocation name: (identifier) @method.call)
                (class_declaration name: (identifier) @type)
                (interface_declaration name: (identifier) @type)
                (type_identifier) @type
                (string_literal) @string
                (character_literal) @string
                (decimal_integer_literal) @number
                (hex_integer_literal) @number
                (decimal_floating_point_literal) @number
                (true) @boolean
                (false) @boolean
                (null_literal) @constant
                (line_comment) @comment
                (block_comment) @comment
                (field_access field: (identifier) @property)
                (formal_parameter name: (identifier) @parameter)
                (marker_annotation name: (identifier) @attribute)
                (annotation name: (identifier) @attribute)
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \";\" \":\"] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"!=\" \"<\" \">\" \"<=\" \">=\" \"&&\" \"||\" \"!\" \"&\" \"|\" \"^\" \"+=\" \"-=\" \"*=\" \"/=\"] @operator
                [\"++\" \"--\" \"instanceof\"] @operator
                [\"class\" \"interface\" \"extends\" \"implements\" \"public\" \"private\"
                  \"protected\" \"static\" \"new\" \"import\" \"package\"
                  \"abstract\" \"final\" \"synchronized\" \"enum\"
                ] @keyword
                [\"if\" \"else\" \"for\" \"while\" \"return\" \"throw\" \"throws\"
                  \"try\" \"catch\" \"finally\" \"break\" \"continue\" \"do\"
                  \"switch\" \"case\" \"default\"
                ] @keyword.control
            ",
            #[cfg(feature = "toml")]
            Self::Toml => "
                (bare_key) @property
                (quoted_key) @property
                (string) @string
                (integer) @number
                (float) @number
                (boolean) @boolean
                (comment) @comment
                [\"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\"=\" \",\" \".\"] @punctuation.delimiter
            ",
            #[cfg(feature = "yaml")]
            Self::Yaml => "
                (block_mapping_pair key: (flow_node) @property)
                (flow_mapping (_ key: (flow_node) @property))
                (double_quote_scalar) @string
                (single_quote_scalar) @string
                (block_scalar) @string
                (integer_scalar) @number
                (float_scalar) @number
                (boolean_scalar) @boolean
                (null_scalar) @constant
                (comment) @comment
                (anchor_name) @function
                (alias_name) @function
                (tag) @attribute
            ",
            #[cfg(feature = "html")]
            Self::Html => "
                (tag_name) @keyword
                (attribute_name) @attribute
                (attribute_value) @string
                (quoted_attribute_value) @string
                (comment) @comment
                (doctype) @keyword
                (raw_text) @string
                [\"<\" \">\" \"</\" \"/>\" ] @punctuation.bracket
                [\"=\"] @operator
            ",
            #[cfg(feature = "latex")]
            Self::Latex => "
                (line_comment) @comment
                (block_comment) @comment
                (generic_command command: (command_name) @keyword)
                (section) @function
                (subsection) @function
                (subsubsection) @function
                (chapter) @function
                (paragraph) @function
                (begin) @keyword
                (end) @keyword
                (class_include) @keyword
                (package_include) @keyword
                (new_command_definition) @keyword
                (label_definition) @variable
                (label_reference) @variable
                (citation) @string
                (inline_formula) @type
                (math_environment) @type
                (displayed_equation) @type
            ",
            #[cfg(feature = "lua")]
            Self::Lua => "
                (function_declaration name: (identifier) @function)
                (function_call name: (identifier) @function.call)
                (function_call name: (dot_index_expression field: (identifier) @method.call))
                (string) @string
                (comment) @comment
                (number) @number
                (true) @boolean
                (false) @boolean
                (nil) @constant
                (dot_index_expression field: (identifier) @property)
                (break_statement) @keyword
                (goto_statement) @keyword
                [\"(\" \")\" \"[\" \"]\" \"{\" \"}\"] @punctuation.bracket
                [\",\" \".\" \";\" \":\"] @punctuation.delimiter
                [\"=\" \"+\" \"-\" \"*\" \"/\" \"%\" \"==\" \"~=\" \"<\" \">\" \"<=\" \">=\" \"..\" \"#\"] @operator
                [\"and\" \"or\" \"not\"] @operator
                [\"function\" \"end\" \"local\"] @keyword
                [\"return\" \"if\" \"then\" \"else\" \"elseif\"
                  \"for\" \"while\" \"do\" \"repeat\" \"until\" \"in\"
                ] @keyword.control
            ",
            #[cfg(feature = "markdown")]
            Self::Markdown => "
                (atx_heading) @function
                (setext_heading) @function
                (fenced_code_block) @string
                (indented_code_block) @string
                (thematic_break) @comment
                (block_quote_marker) @comment
                (block_quote (paragraph) @comment)
                (list_marker_minus) @keyword
                (list_marker_plus) @keyword
                (list_marker_star) @keyword
                (list_marker_dot) @keyword
                (list_marker_parenthesis) @keyword
                (fenced_code_block_delimiter) @comment
                (info_string) @type
            ",
            #[cfg(feature = "sql")]
            Self::Sql => sql_query(),
        }
    }
}

/// `keyword_*` kinds highlighted as `@type` (SQL's built-in type names).
#[cfg(feature = "sql")]
const SQL_TYPE_KEYWORDS: &[&str] = &[
    "int",
    "boolean",
    "binary",
    "varbinary",
    "image",
    "bit",
    "inet",
    "character",
    "smallserial",
    "serial",
    "bigserial",
    "smallint",
    "mediumint",
    "bigint",
    "tinyint",
    "decimal",
    "float",
    "double",
    "numeric",
    "real",
    "money",
    "smallmoney",
    "char",
    "nchar",
    "varchar",
    "nvarchar",
    "varying",
    "text",
    "string",
    "uuid",
    "json",
    "jsonb",
    "xml",
    "bytea",
    "enum",
    "date",
    "datetime",
    "time",
    "datetime2",
    "datetimeoffset",
    "smalldatetime",
    "timestamp",
    "timestamptz",
    "geometry",
    "geography",
    "box2d",
    "box3d",
    "interval",
];

/// `keyword_*` kinds highlighted as `@operator` (word operators).
#[cfg(feature = "sql")]
const SQL_OPERATOR_KEYWORDS: &[&str] = &[
    "in",
    "and",
    "or",
    "not",
    "is",
    "like",
    "ilike",
    "between",
    "exists",
    "union",
    "except",
    "intersect",
];

/// `keyword_*` kinds highlighted as `@keyword.control`.
#[cfg(feature = "sql")]
const SQL_CONTROL_KEYWORDS: &[&str] = &["case", "when", "then", "else", "end"];

/// The SQL highlight query.
///
/// The grammar names every keyword `keyword_<word>` (several hundred of
/// them, across dialects), so rather than a hand-kept list that drifts
/// from the grammar, the keyword groups are generated from the grammar's
/// own node kinds: each `keyword_*` kind goes into exactly one of
/// `@boolean`, `@constant`, `@type`, `@operator`, `@keyword.control` or
/// `@keyword`.
#[cfg(feature = "sql")]
fn sql_query() -> &'static str {
    static QUERY: OnceLock<String> = OnceLock::new();
    QUERY.get_or_init(|| {
        let language: Language = tree_sitter_sequel::LANGUAGE.into();
        let mut kinds: Vec<&'static str> = (0..language.node_kind_count() as u16)
            .filter(|&id| language.node_kind_is_named(id) && language.node_kind_is_visible(id))
            .filter_map(|id| language.node_kind_for_id(id))
            .filter(|kind| kind.starts_with("keyword_"))
            .collect();
        kinds.sort_unstable();
        kinds.dedup();

        let mut groups: [(&str, Vec<&str>); 6] = [
            ("boolean", Vec::new()),
            ("constant", Vec::new()),
            ("type", Vec::new()),
            ("operator", Vec::new()),
            ("keyword.control", Vec::new()),
            ("keyword", Vec::new()),
        ];
        for kind in kinds {
            let word = &kind["keyword_".len()..];
            let group = match word {
                "true" | "false" => 0,
                "null" => 1,
                w if SQL_TYPE_KEYWORDS.contains(&w) => 2,
                w if SQL_OPERATOR_KEYWORDS.contains(&w) => 3,
                w if SQL_CONTROL_KEYWORDS.contains(&w) => 4,
                _ => 5,
            };
            groups[group].1.push(kind);
        }

        let mut query = String::from(
            "
            (comment) @comment
            (marginalia) @comment
            (literal) @string
            ((literal) @number (#match? @number \"^[-+]?[0-9]+$\"))
            ((literal) @number (#match? @number \"^[-+]?[0-9]*\\\\.[0-9]*$\"))
            (create_table (object_reference name: (identifier) @type))
            (create_view (object_reference name: (identifier) @type))
            (create_materialized_view (object_reference name: (identifier) @type))
            (create_index (object_reference name: (identifier) @type))
            (alter_table (object_reference name: (identifier) @type))
            (drop_table (object_reference name: (identifier) @type))
            (insert (object_reference name: (identifier) @type))
            (relation (object_reference name: (identifier) @type))
            (field (object_reference name: (identifier) @type))
            (create_function (object_reference name: (identifier) @function))
            (invocation (object_reference name: (identifier) @function.call))
            (field name: (identifier) @property)
            (relation alias: (identifier) @variable)
            (term alias: (identifier) @variable)
            (parameter) @parameter
            [\"+\" \"-\" \"*\" \"/\" \"%\" \"^\" \"=\" \"<\" \"<=\" \"!=\" \">=\" \">\" \"<>\" (op_other) (op_unary_other)] @operator
            [\"(\" \")\"] @punctuation.bracket
            [\";\" \",\" \".\"] @punctuation.delimiter
            ",
        );
        for (scope, kinds) in &groups {
            if kinds.is_empty() {
                continue;
            }
            query.push('[');
            for kind in kinds {
                query.push_str(" (");
                query.push_str(kind);
                query.push(')');
            }
            query.push_str(" ] @");
            query.push_str(scope);
            query.push('\n');
        }
        query
    })
}
