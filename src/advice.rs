#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicPatternFamily {
    Concatenation,
    TernarySuffix,
    TemplateInterpolation,
    GlobRuntimeMapping,
    FrameworkBinding,
    AssetMapImport,
}

#[derive(Debug, Clone, Copy)]
pub struct PatternAdvice {
    pub code: &'static str,
    pub title: &'static str,
    pub recommendation: &'static str,
}

pub const CONCATENATION_ADVICES: &[PatternAdvice] = &[PatternAdvice {
    code: "DYN-CONCAT-001",
    title: "Prefer complete asset paths",
    recommendation: "Avoid assembling asset paths from fragments. Store every complete path in a typed readonly map and select it by a stable key.",
}];

pub const TERNARY_SUFFIX_ADVICES: &[PatternAdvice] = &[PatternAdvice {
    code: "DYN-TERNARY-001",
    title: "Select complete variant paths",
    recommendation: "Put the conditional around complete asset paths or constants. Avoid adding an optional suffix to a shared path fragment.",
}];

pub const TEMPLATE_INTERPOLATION_ADVICES: &[PatternAdvice] = &[PatternAdvice {
    code: "DYN-TEMPLATE-001",
    title: "Use a finite variant allowlist",
    recommendation: "Constrain interpolated values to a finite enum or union, then resolve them through a static asset map with an explicit fallback.",
}];

pub const GLOB_RUNTIME_MAPPING_ADVICES: &[PatternAdvice] = &[PatternAdvice {
    code: "DYN-GLOB-001",
    title: "Keep runtime asset sets bounded",
    recommendation: "Keep glob and base paths literal and narrowly scoped. For runtime-driven assets, generate and commit an explicit asset manifest.",
}];

pub const FRAMEWORK_BINDING_ADVICES: &[PatternAdvice] = &[PatternAdvice {
    code: "DYN-BINDING-001",
    title: "Bind a pre-resolved asset",
    recommendation: "Bind src or href to a pre-resolved constant or static import. Keep framework template expressions free from path construction.",
}];

pub const ASSET_MAP_IMPORT_ADVICES: &[PatternAdvice] = &[PatternAdvice {
    code: "DYN-ASSET-MAP-001",
    title: "Centralize asset resolution",
    recommendation: "Prefer static imports or URL constructors in a typed readonly asset map. Resolve stable keys with an explicit fallback.",
}];

pub fn advice_for(family: DynamicPatternFamily) -> &'static PatternAdvice {
    match family {
        DynamicPatternFamily::Concatenation => &CONCATENATION_ADVICES[0],
        DynamicPatternFamily::TernarySuffix => &TERNARY_SUFFIX_ADVICES[0],
        DynamicPatternFamily::TemplateInterpolation => &TEMPLATE_INTERPOLATION_ADVICES[0],
        DynamicPatternFamily::GlobRuntimeMapping => &GLOB_RUNTIME_MAPPING_ADVICES[0],
        DynamicPatternFamily::FrameworkBinding => &FRAMEWORK_BINDING_ADVICES[0],
        DynamicPatternFamily::AssetMapImport => &ASSET_MAP_IMPORT_ADVICES[0],
    }
}

pub fn advice_by_code(code: &str) -> Option<&'static PatternAdvice> {
    [
        CONCATENATION_ADVICES,
        TERNARY_SUFFIX_ADVICES,
        TEMPLATE_INTERPOLATION_ADVICES,
        GLOB_RUNTIME_MAPPING_ADVICES,
        FRAMEWORK_BINDING_ADVICES,
        ASSET_MAP_IMPORT_ADVICES,
    ]
    .into_iter()
    .flatten()
    .find(|advice| advice.code == code)
}
