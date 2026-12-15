#[cfg(test)]
// This file is included as `mod tests` from main.rs; the inner module keeps
// every test case in one flat list without an extra nesting level in paths
// beyond this deliberate, documented inception.
#[allow(clippy::module_inception)]
mod tests {
    use crate::{ast::Item, lexer::Lexer, parser::Parser};

    #[test]
    fn parses_function_and_class() {
        let src = r#"
            fn add(a: int, b: int) -> int { return a + b; }
            class Box { var value: int = 1; }
        "#;
        let tokens = Lexer::new(src).tokenize().unwrap();
        let module = Parser::new(tokens).parse_module().unwrap();
        assert_eq!(module.items.len(), 2);
        assert!(matches!(module.items[0], Item::Function(_)));
        assert!(matches!(module.items[1], Item::Class(_)));
    }

    #[test]
    fn parses_operator_precedence_expression() {
        let src = "fn main() { let x = 1 + 2 * 3 ** 2; }";
        let tokens = Lexer::new(src).tokenize().unwrap();
        let module = Parser::new(tokens).parse_module().unwrap();
        assert_eq!(module.items.len(), 1);
    }
    #[test]
    fn lexer_parses_integer_and_float_in_separate_paths() {
        let tokens = Lexer::new("42 3.125").tokenize().unwrap();
        assert!(matches!(&tokens[0].kind, crate::token::TokenKind::Int(42)));
        assert!(
            matches!(&tokens[1].kind, crate::token::TokenKind::Float(v) if (*v - 3.125).abs() < f64::EPSILON)
        );
    }

    #[test]
    fn lexer_reports_integer_overflow() {
        let errors = Lexer::new("9223372036854775808").tokenize().unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("integer literal") && e.message.contains("i64")));
    }

    #[test]
    fn lexer_parses_scientific_notation_floats() {
        let cases: &[(&str, f64)] = &[
            ("1e5", 100_000.0),
            ("1.5e3", 1_500.0),
            ("1E3", 1_000.0),
            ("2.5e-2", 0.025),
            (".5e2", 50.0),
            ("1e+3", 1_000.0),
            ("1.0e308", 1.0e308),
            ("1e-5", 0.00001),
            ("1E-2", 0.01),
            ("6.02e23", 6.02e23),
        ];
        for (src, expected) in cases {
            let tokens = Lexer::new(src).tokenize().unwrap();
            assert!(
                matches!(&tokens[0].kind, crate::token::TokenKind::Float(v) if (v - expected).abs() < f64::EPSILON.max(expected.abs() * 1e-12)),
                "src={src:?} expected Float({expected}), got {:?}",
                tokens[0].kind
            );
        }
    }

    #[test]
    fn lexer_rejects_invalid_exponent_floats() {
        for src in ["1e", "1.5e", "1e+", "1e-", ".5e", "1.5e-", "1eabc"] {
            let errors = Lexer::new(src).tokenize().unwrap_err();
            assert!(
                errors
                    .iter()
                    .any(|e| e.message.contains("invalid") && e.message.contains("literal")),
                "src={src:?} expected invalid-literal error, got {errors:?}"
            );
        }
    }

    #[test]
    fn lexer_rejects_trailing_letters_after_numeric_literal() {
        for src in ["123abc", "1e5x", "1e5e6", "1_000"] {
            let errors = Lexer::new(src).tokenize().unwrap_err();
            assert!(
                errors
                    .iter()
                    .any(|e| e.message.contains("invalid numeric literal")),
                "src={src:?} expected invalid-numeric-literal error, got {errors:?}"
            );
        }
    }

    #[test]
    fn lexer_rejects_unknown_escape_sequences() {
        let errors = Lexer::new(r#""bad\q""#).tokenize().unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("invalid escape sequence")));
    }

    #[test]
    fn lexer_preserves_unicode_string_contents() {
        let tokens = Lexer::new(r#""Halo 世界 🌏""#).tokenize().unwrap();
        assert!(matches!(&tokens[0].kind, crate::token::TokenKind::Str(v) if v == "Halo 世界 🌏"));
    }

    #[test]
    fn lexer_tracks_line_and_column_after_newline() {
        let tokens = Lexer::new("let a = 1;\nlet b = 2;").tokenize().unwrap();
        assert_eq!(tokens[5].line, 2);
        assert_eq!(tokens[6].column, 5);
    }
}

#[cfg(test)]
mod type_system_tests {
    use crate::{lexer::Lexer, parser::Parser, semantic};

    fn check(src: &str) -> Result<(), Vec<crate::diagnostic::Diagnostic>> {
        let tokens = Lexer::new(src).tokenize().unwrap();
        let module = Parser::new(tokens).parse_module().unwrap();
        semantic::validate(&module)
    }

    #[test]
    fn infers_local_types_and_checks_function_calls() {
        let src = r#"
            fn add(a: int, b: int) -> int { return a + b; }
            fn main() { let result = add(20, 22); print(result); }
        "#;
        assert!(check(src).is_ok());
    }

    #[test]
    fn rejects_top_level_executable_statements() {
        // Regression: a top-level assignment used to be silently dropped by
        // TypedHIR lowering, so the global initializer value survived and
        // `main` printed the old value with no diagnostic at all.
        let errs = check(
            r#"var author: str = "Juan Hulu"; author = "Juan"; fn main() -> int { print(author); return 0; }"#,
        )
        .unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.message.contains("assignment to 'author'")));
        assert!(errs.iter().any(|e| e.help.is_some()));
        assert!(check(r#"print("hi"); fn main() { }"#).is_err());
        // The same assignment inside main is fine.
        assert!(check(
            r#"var author: str = "Juan Hulu"; fn main() -> int { author = "Juan"; print(author); return 0; }"#
        )
        .is_ok());
    }

    #[test]
    fn checks_instance_method_calls_without_explicit_receiver_argument() {
        let src = r#"
            class Animal {
                fn speak(self) -> str { return "sound"; }
            }
            class Dog(Animal) {
                fn speak(self) -> str { return "woof"; }
            }
            fn main() {
                let animal = Animal();
                let dog = Dog();
                print(animal.speak());
                print(dog.speak());
            }
        "#;
        assert!(check(src).is_ok());
    }

    #[test]
    fn rejects_instance_method_call_with_wrong_explicit_arguments() {
        let errors = check(r#"class Box { fn get(self) -> int { return 1; } } fn main() { let b = Box(); b.get(2); }"#).unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("expects 0 argument(s), received 1")));
    }

    #[test]
    fn rejects_mixed_numeric_and_string_addition() {
        let errors = check("fn main() { let x = 1 + \"two\"; }").unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("numeric operands")));
    }

    #[test]
    fn rejects_assignment_to_immutable_binding() {
        let errors = check("fn main() { let x: int = 1; x = 2; }").unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("immutable binding 'x'")));
    }

    #[test]
    fn rejects_wrong_argument_and_return_types() {
        let errors =
            check("fn take(x: int) -> str { return x; } fn main() { take(\"bad\"); }").unwrap_err();
        assert!(errors.iter().any(|e| e.message.contains("type mismatch")));
    }

    #[test]
    fn checks_generic_function_instantiation_at_distinct_call_sites() {
        let src = r#"fn identity<T>(value: T) -> T { return value; } fn main() { let a = identity(42); let b = identity("hello"); }"#;
        assert!(check(src).is_ok());
    }

    #[test]
    fn validates_boolean_conditions_and_iterables() {
        let errors =
            check("fn main() { if 42 { print(1); } for x in 7 { print(x); } }").unwrap_err();
        assert!(errors.iter().any(|e| e.message.contains("if condition")));
        assert!(errors.iter().any(|e| e.message.contains("not iterable")));
    }

    #[test]
    fn walrus_declares_and_assigns_in_conditions() {
        check("fn main() { var i: int = 0; while (i := i + 1) <= 3 { print(i); } print(i); }")
            .unwrap();
        check("fn main() { if (y := 5) > 3 { print(y); } }").unwrap();
        check("fn main() { let x = 1; if (x := 2) > 0 { } }").unwrap_err();
        check("fn main() { if (y := len([1, 2])) > 0 { print(y); } }").unwrap();
    }

    #[test]
    fn chained_comparisons_desugar_to_conjunction() {
        check("fn main() { var b: int = 2; if 1 < b < 3 { print(1); } }").unwrap();
        check("fn main() { if 1 <= 2 <= 2 < 3 { print(1); } }").unwrap();
        check("fn main() { var x: int = 2; if x == 2 == 2 { print(1); } }").unwrap();
        check("fn main() { var b: int = 5; if 1 < b < 3 { print(1); } }").unwrap();
    }

    #[test]
    fn slices_on_str_list_and_any() {
        check("fn main() { var a: List<int> = [0, 1, 2]; print(a[1:]); print(a[-1:]); print(a[::-1]); print(a[:2]); }").unwrap();
        check("fn main() { var s: str = \"hello\"; print(s[1:3]); print(s[::-1]); }").unwrap();
        check(
            "fn main() { var a: any = [1, 2, 3]; print(a[1:]); var n: any = None; print(a[n:2]); }",
        )
        .unwrap();
        check("fn main() { var a: List<int> = [1]; print(a[\"x\":2]); }").unwrap_err();
        check("fn main() { var x: int = 5; print(x[1:2]); }").unwrap_err();
    }

    #[test]
    fn do_while_runs_body_once_before_testing() {
        check("fn main() { var i: int = 0; do { print(i); i = i + 1; } while (i < 3); }").unwrap();
        check("fn main() { var j: int = 10; do { print(j); j = j + 1; } while (j < 3); }").unwrap();
        check("fn main() { var c: int = 0; do { c = c + 1; if c == 2 { continue; } print(c); } while (c < 3); }").unwrap();
    }

    #[test]
    fn for_else_and_while_else_run_without_break() {
        check("fn main() { for y in [5, 6] { print(y); } else { print(9); } }").unwrap();
        check("fn main() { for y in [5, 6] { if y == 6 { break; } } else { print(9); } }").unwrap();
        check("fn main() { var m: int = 0; while m < 2 { m = m + 1; } else { print(m); } }")
            .unwrap();
        check("fn main() { var m: int = 0; while m < 9 { m = m + 1; if m == 3 { break; } } else { print(9); } }").unwrap();
        // A break in a nested loop must not suppress the outer else.
        check("fn main() { for a in [1, 2] { for b in [3] { break; } } else { print(9); } }")
            .unwrap();
    }
}

#[cfg(test)]
mod return_flow_tests {
    use crate::{lexer::Lexer, parser::Parser, semantic};

    fn check(src: &str) -> Result<(), Vec<crate::diagnostic::Diagnostic>> {
        let tokens = Lexer::new(src).tokenize().unwrap();
        let module = Parser::new(tokens).parse_module().unwrap();
        semantic::validate(&module)
    }

    #[test]
    fn accepts_return_on_both_if_branches() {
        assert!(
            check("fn choose(flag: bool) -> int { if flag { return 1; } else { return 2; } }")
                .is_ok()
        );
    }

    #[test]
    fn accepts_return_from_try_when_finally_completes_normally() {
        assert!(
            check("fn value() -> int { try { return 17; } finally { print(\"cleanup\"); } }")
                .is_ok()
        );
    }

    #[test]
    fn accepts_returns_from_try_and_all_handlers() {
        assert!(
            check("fn value() -> int { try { return 17; } except ValueError { return 42; } }")
                .is_ok()
        );
    }

    #[test]
    fn rejects_non_void_function_with_missing_return_path() {
        let errors = check("fn choose(flag: bool) -> int { if flag { return 1; } }").unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("may finish without returning")));
    }

    #[test]
    fn rejects_return_value_from_void_function() {
        let errors = check("fn run() -> void { return 1; }").unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("type mismatch in return value")));
    }

    #[test]
    fn rejects_return_outside_function() {
        let errors = check("return 1;").unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("return used outside a function")));
    }
}

#[cfg(test)]
mod v04_tests {
    use crate::typed_hir::{Type, Unifier};
    #[test]
    fn generic_unifier_resolves_nested_list_variables() {
        let mut u = Unifier::default();
        let t = u.fresh();
        let got = u
            .unify(
                &Type::List(Box::new(t.clone())),
                &Type::List(Box::new(Type::Int)),
            )
            .unwrap();
        assert_eq!(got, Type::List(Box::new(Type::Int)));
        assert_eq!(u.resolve(&t), Type::Int);
    }
    #[test]
    fn generic_unifier_resolves_applied_user_types() {
        let mut u = Unifier::default();
        let t = u.fresh();
        let pattern = Type::Applied("Box".into(), vec![t.clone()]);
        let actual = Type::Applied("Box".into(), vec![Type::Int]);
        let resolved = u.unify(&pattern, &actual).unwrap();
        assert_eq!(resolved, Type::Applied("Box".into(), vec![Type::Int]));
        assert_eq!(u.resolve(&t), Type::Int);
    }

    #[test]
    fn generic_unifier_rejects_infinite_types() {
        let mut u = Unifier::default();
        let t = u.fresh();
        assert!(u.unify(&t, &Type::List(Box::new(t.clone()))).is_err());
    }
}

#[cfg(test)]
mod generic_hir_tests {
    use crate::{
        lexer::Lexer,
        parser::Parser,
        typed_hir::{self, instantiate_generic, Type, Unifier},
    };
    #[test]
    fn parses_generic_function_and_instantiates_per_call_type() {
        let src="fn identity<T>(value: T) -> T { return value; } fn unwrap<T>(value: Box<T>) -> T { return 1; } fn main() { let x = identity(42); }";
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let hir = typed_hir::lower(&module);
        let f = hir.functions.iter().find(|f| f.name == "identity").unwrap();
        assert_eq!(f.generic_params, vec!["T".to_string()]);
        let mut unifier = Unifier::default();
        let instance = instantiate_generic(f, &[Type::Int], &mut unifier).unwrap();
        assert_eq!(instance.params, vec![Type::Int]);
        assert_eq!(instance.result, Type::Int);
        let second = instantiate_generic(f, &[Type::Str], &mut Unifier::default()).unwrap();
        assert_eq!(second.result, Type::Str);
        let unwrap = hir.functions.iter().find(|f| f.name == "unwrap").unwrap();
        let boxed = Type::Applied("Box".into(), vec![Type::Int]);
        let boxed_instance =
            instantiate_generic(unwrap, &[boxed], &mut Unifier::default()).unwrap();
        assert_eq!(boxed_instance.result, Type::Int);
    }
}

#[cfg(test)]
mod class_layout_tests {
    use crate::{class_model::ClassModel, lexer::Lexer, parser::Parser};
    #[test]
    fn rejects_duplicate_class_declarations_instead_of_overwriting() {
        let src = r#"class Box { var first: int; } class Box { var second: int; } fn main() {}"#;
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let errors = ClassModel::build(&module).unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("duplicate class declaration 'Box'")));
    }
    #[test]
    fn accepts_parameterized_base_with_erased_layout() {
        // Generic bases share the base class's single erased runtime
        // implementation: `Child(Base<int>)` lays out exactly like
        // `Child(Base)`, with the base field slot erased to `any`
        // (precision lives in the semantic checker, not the layout).
        let src = r#"class Base<T> { var v: T; } class Child(Base<int>) {} fn main() {}"#;
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let model = ClassModel::build(&module).unwrap();
        let child = &model.classes["Child"];
        assert_eq!(child.base.as_deref(), Some("Base"));
        assert!(child.fields.contains_key("v"), "inherited field missing");
        assert!(
            matches!(
                child.field_types.get("v"),
                Some(crate::ast::TypeExpr::Named(n)) if n == "any"
            ),
            "generic field must be erased to any in the native layout, got {:?}",
            child.field_types.get("v")
        );
    }
    #[test]
    fn rejects_override_with_incompatible_parameter_or_return_type() {
        let src = r#"class Base { fn value(self, n: int) -> int { return n; } } class Child(Base) { fn value(self, n: str) -> int { return 1; } } fn main() {}"#;
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let errors = ClassModel::build(&module).unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("does not match inherited signature")));
    }
    #[test]
    fn rejects_override_with_incompatible_return_type() {
        let src = r#"class Base { fn value(self) -> int { return 1; } } class Child(Base) { fn value(self) -> str { return "child"; } } fn main() {}"#;
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let errors = ClassModel::build(&module).unwrap_err();
        assert!(errors
            .iter()
            .any(|e| e.message.contains("does not match inherited signature")));
    }
    #[test]
    fn accepts_override_with_identical_signature() {
        let src = r#"class Base { fn value(self, n: int) -> int { return n; } } class Child(Base) { fn value(self, n: int) -> int { return n + 1; } } fn main() {}"#;
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(ClassModel::build(&module).is_ok());
    }
    #[test]
    fn accepts_override_when_receiver_types_are_class_specific() {
        let src = r#"class Animal { fn speak(self: Animal) -> str { return "sound"; } } class Dog(Animal) { fn speak(self: Dog) -> str { return "woof"; } } fn main() {}"#;
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(ClassModel::build(&module).is_ok());
    }
    #[test]
    fn semantic_inheritance_is_independent_of_source_declaration_order() {
        use crate::semantic;
        let src = r#"
            class Leaf(Middle) { fn read(self) -> int { self.value; return self.id; } }
            class Middle(Base) { }
            class Base { var id: int; fn value(self) -> int { return self.id; } }
            fn main() { }
        "#;
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(semantic::validate(&module).is_ok());
        assert!(ClassModel::build(&module).is_ok());
    }
    #[test]
    fn computes_inherited_layout_pointer_maps_and_override_slots() {
        let src = r#"class Base { var id: int; fn speak(self) -> int { return 1; } } class Child(Base) { var parent: Base; fn speak(self) -> int { return 2; } } fn main() {}"#;
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let model = ClassModel::build(&module).unwrap();
        let base = &model.classes["Base"];
        let child = &model.classes["Child"];
        assert_eq!(base.field_offsets["id"], 0);
        assert_eq!(base.field_order, vec!["id".to_string()]);
        assert_eq!(
            child.field_order,
            vec!["id".to_string(), "parent".to_string()]
        );
        assert_eq!(child.field_offsets["id"], 0);
        assert_eq!(child.field_offsets["parent"], 8);
        assert_eq!(child.pointer_offsets, vec![8]);
        assert_eq!(base.methods["speak"], child.methods["speak"]);
        assert_eq!(base.method_order, vec!["speak".to_string()]);
        assert_eq!(child.method_order, vec!["speak".to_string()]);
        assert_eq!(model.resolve_method("Child", "speak").unwrap().0, "Child");
    }
}

#[cfg(test)]
mod precise_gc_heap_tests {
    use crate::runtime::{Heap, TraceDescriptor};

    #[test]
    fn rust_runtime_abi_version_matches_native_header_v5() {
        assert_eq!(crate::runtime::swpl_runtime_abi_version(), 5);
    }

    #[test]
    fn traces_cycles_and_reclaims_objects_after_last_root_is_removed() {
        let mut heap = Heap::new();
        let descriptor = heap.register_descriptor(TraceDescriptor {
            pointer_offsets: vec![0],
        });
        let parent = heap.alloc(8, descriptor);
        let child = heap.alloc(8, descriptor);

        heap.get_mut(parent).unwrap()[0..8].copy_from_slice(&child.0.to_ne_bytes());
        heap.get_mut(child).unwrap()[0..8].copy_from_slice(&parent.0.to_ne_bytes());
        heap.root(parent);

        heap.collect();
        assert_eq!(
            heap.live_objects(),
            2,
            "reachable cyclic objects must survive"
        );

        heap.unroot(parent);
        heap.collect();
        assert_eq!(
            heap.live_objects(),
            0,
            "unreachable cyclic objects must be reclaimed"
        );
    }

    #[test]
    fn ignores_pointer_offsets_outside_object_payload() {
        let mut heap = Heap::new();
        let descriptor = heap.register_descriptor(TraceDescriptor {
            pointer_offsets: vec![usize::MAX],
        });
        let object = heap
            .try_alloc(8, descriptor)
            .expect("out-of-payload sentinel offsets are ignored");
        heap.root(object);
        heap.collect();
        assert_eq!(heap.live_objects(), 1);
    }

    #[test]
    fn checked_allocation_rejects_invalid_gc_descriptors_without_panicking() {
        let mut heap = Heap::new();
        let out_of_bounds = heap.register_descriptor(TraceDescriptor {
            pointer_offsets: vec![8],
        });
        let misaligned = heap.register_descriptor(TraceDescriptor {
            pointer_offsets: vec![1],
        });
        assert!(heap
            .try_alloc(8, out_of_bounds)
            .unwrap_err()
            .contains("exceeds object payload"));
        assert!(heap
            .try_alloc(16, misaligned)
            .unwrap_err()
            .contains("not pointer-aligned"));
        assert_eq!(heap.live_objects(), 0);
    }

    #[test]
    fn checked_allocation_reports_unknown_descriptor() {
        let mut heap = Heap::new();
        assert!(heap
            .try_alloc(8, 99)
            .unwrap_err()
            .contains("invalid GC descriptor"));
    }
}

#[cfg(test)]
mod map_literal_parser_tests {
    use crate::{ast::Item, lexer::Lexer, parser::Parser};
    #[test]
    fn parses_map_literals_in_variable_initializers() {
        let module = Parser::new(
            Lexer::new("fn main() { let values = {1: 10, 2: 20}; }")
                .tokenize()
                .unwrap(),
        )
        .parse_module()
        .unwrap();
        assert!(matches!(module.items.first(), Some(Item::Function(_))));
    }
}

#[cfg(test)]
mod native_collection_semantics_tests {
    use crate::{lexer::Lexer, parser::Parser, semantic};
    #[test]
    fn accepts_integer_map_key_iteration_and_index_mutation() {
        let source="fn main() { var values: Map<int, int> = {1: 10, 2: 20}; values[2] = 30; for key in values { print(values[key]); } }";
        let module = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(semantic::validate(&module).is_ok());
    }

    #[test]
    fn rejects_map_assignment_with_wrong_key_type() {
        let source = r#"fn main() { var values: Map<int, int> = {1: 10}; values["wrong"] = 30; }"#;
        let module = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(semantic::validate(&module).is_err());
    }

    #[test]
    fn rejects_map_assignment_with_wrong_value_type() {
        let source = r#"fn main() { var values: Map<int, int> = {1: 10}; values[1] = "wrong"; }"#;
        let module = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(semantic::validate(&module).is_err());
    }
}

#[cfg(test)]
mod generic_native_collection_tests {
    use crate::{lexer::Lexer, parser::Parser, semantic};

    fn parse_and_validate(source: &str) -> Result<crate::ast::Module, Vec<String>> {
        let module = Parser::new(
            Lexer::new(source)
                .tokenize()
                .map_err(|e| e.iter().map(|d| d.message.clone()).collect::<Vec<_>>())?,
        )
        .parse_module()
        .map_err(|e| e.iter().map(|d| d.message.clone()).collect::<Vec<_>>())?;
        semantic::validate(&module)
            .map_err(|e| e.iter().map(|d| d.message.clone()).collect::<Vec<_>>())?;
        Ok(module)
    }

    #[test]
    fn accepts_lowercase_and_bracket_collection_type_aliases() {
        // Canonical Python spellings (`list[int]`, `dict[str, int]`),
        // lowercase angle spellings, bare dynamic spellings, legacy
        // `List`/`Map`, nested collections, and bracket generic
        // declarations all lower to the same native collection types.
        let source = r#"
            class Box[T] {
                var value: T;
                fn __init__(self, value: T) { self.value = value; }
                fn get(self) -> T { return self.value; }
            }
            fn identity[T](value: T) -> T { return value; }
            fn total(values: list[int]) -> int {
                var sum: int = 0;
                for value in values { sum += value; }
                return sum;
            }
            fn lookup(values: dict[str, int]) -> int { return values["answer"]; }
            fn main() {
                var bracket_list: list[int] = [1, 2, 3];
                var bracket_dict: dict[str, any] = {"answer": 42};
                var angle_list: list<int> = [4, 5];
                var angle_dict: dict<str, int> = {"answer": 42};
                var legacy_list: List<int> = [6];
                var legacy_map: Map<str, int> = {"answer": 42};
                var bare_list: list = [1, "two"];
                var bare_dict: dict = {"answer": 42};
                var nested: list[dict[str, int]] = [{"answer": 42}];
                var box: Box[int] = Box(42);
                print(total(bracket_list));
                print(lookup(angle_dict));
                print(total(legacy_list));
                print(lookup(legacy_map));
                print(len(bare_list));
                print(len(bare_dict));
                print(nested[0]["answer"]);
                print(box.get());
                print(identity(42));
            }
        "#;
        let module = parse_and_validate(source).unwrap();
        let hir = crate::typed_hir::lower(&module);
        assert!(hir.diagnostics.is_empty(), "{:?}", hir.diagnostics);
    }

    #[test]
    fn rejects_wrong_bracket_dict_value_and_key_types() {
        for source in [
            r#"fn main() { var values: dict[str, int] = {"answer": "42"}; }"#,
            r#"fn main() { var values: dict[str, int] = {42: 42}; }"#,
            r#"fn main() { var values: dict<str, int> = {"answer": "42"}; }"#,
        ] {
            assert!(
                parse_and_validate(source).is_err(),
                "source should be rejected: {source}"
            );
        }
    }

    #[test]
    fn accepts_string_list_and_integer_key_string_map_mutation() {
        let source = r#"fn main() {
            var names: List<str> = ["Ada", "Grace"];
            names[1] = "Hopper";
            var labels: Map<int, str> = {1: "one", 2: "two"};
            labels[2] = "second";
            for name in names { print(name); }
            print(labels[2]);
        }"#;
        let module = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(semantic::validate(&module).is_ok());
    }
}

#[cfg(test)]
mod syntax_foundation_tests {
    use crate::{
        ast::{Item, Stmt},
        lexer::Lexer,
        parser::Parser,
    };

    #[test]
    fn parses_namespace_import_with_alias() {
        let m = Parser::new(
            Lexer::new("import net.http as http\nfn main() { http.get(); }")
                .tokenize()
                .unwrap(),
        )
        .parse_module()
        .unwrap();
        match &m.items[0] {
            Item::Import(i) => {
                assert_eq!(i.module, vec!["net", "http"]);
                assert_eq!(i.alias.as_deref(), Some("http"));
            }
            _ => panic!("expected import"),
        }
    }

    #[test]
    fn parses_comma_separated_imports() {
        // Python-style `import a, b.c as ab, d;` must yield one decl each.
        let m = Parser::new(
            Lexer::new("import mod_a, net.http as http, mod_c;\nfn main() { print(1); }")
                .tokenize()
                .unwrap(),
        )
        .parse_module()
        .unwrap();
        let mods: Vec<Vec<String>> = m
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Import(d) => Some(d.module.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            mods,
            vec![
                vec!["mod_a".to_string()],
                vec!["net".to_string(), "http".to_string()],
                vec!["mod_c".to_string()]
            ]
        );
        let alias = m.items.iter().find_map(|i| match i {
            Item::Import(d) if d.module.len() == 2 => d.alias.clone(),
            _ => None,
        });
        assert_eq!(alias.as_deref(), Some("http"));
    }

    #[test]
    fn rejects_class_named_any_as_reserved() {
        // `Any` is the reserved alias of the dynamic type `any`; a user
        // class with that name would make the spelling ambiguous.
        let err = Parser::new(
            Lexer::new("class Any { var x: int = 0; }\nfn main() {}")
                .tokenize()
                .unwrap(),
        )
        .parse_module()
        .unwrap_err();
        assert_eq!(err.len(), 1);
        assert!(err[0].message.contains("reserved"), "{:?}", err[0].message);
        assert_eq!(err[0].line, 1);
    }

    #[test]
    fn rejects_generic_parameter_named_any_as_reserved() {
        for src in [
            "fn id<Any>(x: Any) -> Any { return x; }\nfn main() {}",
            "fn id<T, Any>(x: Any) -> Any { return x; }\nfn main() {}",
            "class Box<Any> { var v: Any; }\nfn main() {}",
        ] {
            let err = Parser::new(Lexer::new(src).tokenize().unwrap())
                .parse_module()
                .unwrap_err();
            assert!(
                err[0]
                    .message
                    .contains("generic parameter 'Any' is reserved"),
                "{:?}",
                err[0].message
            );
        }
    }

    #[test]
    fn missing_initializer_anchors_at_equals_not_next_line() {
        // Maintainer case: `let test =` on line 3 with the closing brace
        // on line 5 must error at line 3 (the `=`), naming the variable,
        // with the offending token demoted to a note.
        let src = "fn main() {\n    print(1);\n    let test =\n    \n}\n";
        let err = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap_err();
        assert_eq!(err.len(), 1);
        assert_eq!(err[0].line, 3, "{:?}", err[0].message);
        assert!(
            err[0]
                .message
                .contains("missing initializer for variable 'test'"),
            "{:?}",
            err[0].message
        );
        assert!(
            err[0].notes.iter().any(|n| n.contains("line 5")),
            "{:?}",
            err[0].notes
        );
    }

    #[test]
    fn missing_operands_anchor_at_operator_and_keyword() {
        let cases: [(&str, &str, usize); 5] = [
            (
                "fn main() { var x: int = 1 + ; }",
                "missing operand after '+'",
                1,
            ),
            ("fn main() { if ; {} }", "missing condition after 'if'", 1),
            (
                "fn main() { while ; {} }",
                "missing condition after 'while'",
                1,
            ),
            (
                "fn main() { for x in ; {} }",
                "missing iterable after 'in'",
                1,
            ),
            (
                "fn f() { return ); } fn main() {}",
                "missing return value after 'return'",
                1,
            ),
        ];
        for (src, needle, line) in cases {
            let err = Parser::new(Lexer::new(src).tokenize().unwrap())
                .parse_module()
                .unwrap_err();
            assert_eq!(err.len(), 1, "{src}");
            assert_eq!(err[0].line, line, "{src}: {:?}", err[0].message);
            assert!(
                err[0].message.contains(needle),
                "{src}: {:?}",
                err[0].message
            );
            assert!(!err[0].message.contains("got RBrace"), "{src}");
        }
    }

    #[test]
    fn for_over_literal_and_unpack_targets_parse() {
        // `for x in [1, 2]` binds the literal via a hidden temporary;
        // multi-target `for a, b in …` declares its targets per iteration.
        for src in [
            "fn main() { for x in [1, 2] { print(x); } }",
            "fn main() { for k in {\"a\": 1} { print(k); } }",
            "fn main() { for a, b in [[1, 2]] { print(a + b); } }",
        ] {
            Parser::new(Lexer::new(src).tokenize().unwrap())
                .parse_module()
                .unwrap();
        }
    }

    #[test]
    fn allows_index_and_for_over_any_dynamically() {
        // Direct Index/For over `any` dispatch on runtime tags (len,
        // subscript, set-item, iteration); the result/element type is
        // `any`. Bind-first remains valid and narrows statically.
        // Indexing a *typed* container with an `any` key and indexing
        // an `any` with a non-int/str key stay fail-closed.
        use crate::semantic;
        for src in [
            "fn main() { var a: any = [1, 2]; print(a[0]); }",
            "fn main() { var a: any = [1, 2]; for x in a { print(x); } }",
            "fn main() { var a: any = [1, 2]; var xs: List<any> = a; for x in xs { print(x); } print(xs[0]); }",
            "fn main() { var a: any = [1, 2]; a[1] = 9; a[0] += 3; print(a); }",
            "fn main() { var a: any = [1, 2]; print(len(a)); }",
        ] {
            let module = Parser::new(Lexer::new(src).tokenize().unwrap())
                .parse_module()
                .unwrap();
            assert!(
                semantic::validate(&module).is_ok(),
                "{src}: {:?}",
                semantic::validate(&module).err().map(|errs| errs
                    .iter()
                    .map(|d| d.message.clone())
                    .collect::<Vec<_>>())
            );
        }
        let (src, needle) = (
            "fn main() { var a: any = [1, 2]; print(a[1.5]); }",
            "cannot index a value of type any with a float index",
        );
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let err = semantic::validate(&module).unwrap_err();
        assert!(
            err.iter().any(|d| d.message.contains(needle)),
            "{src}: {:?}",
            err.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
    }

    #[test]
    fn user_decorators_are_accepted_at_check_time() {
        // User decorators are now accepted at check time (parsed and stored).
        // They will be applied at runtime during module initialization.
        // Built-in decorators @property/@staticmethod/@classmethod/
        // @abstractmethod (folded by the parser) stay valid.
        use crate::semantic;
        for src in [
            "@trace\nfn inc(x: int) -> int { return x + 1; }\nfn main() { print(inc(1)); }",
            "@trace(3)\nfn inc(x: int) -> int { return x + 1; }\nfn main() {}",
            "class C { @trace fn m(self) -> int { return 1; } }\nfn main() {}",
            "@register\nclass Foo { var x: int = 0; }\nfn main() {}",
        ] {
            let module = Parser::new(Lexer::new(src).tokenize().unwrap())
                .parse_module()
                .unwrap();
            // Should pass semantic validation (no error for user decorators)
            assert!(
                semantic::validate(&module).is_ok(),
                "{src} should pass check"
            );
        }
        // Built-in forms stay valid, including @abstractmethod on a class.
        let ok = "class C { var n: int = 0; @staticmethod fn make() -> int { return 41; } @classmethod fn kind(cls) -> str { return \"c\"; } @property fn doubled(self) -> int { return self.n * 2; } @doubled.setter fn doubled(self, v: int) { self.n = v; } @abstractmethod fn area(self) -> int { return 0; } }\n@abstractmethod\nclass Shape { @abstractmethod fn area(self) -> int { return 0; } }\nfn main() {}";
        let module = Parser::new(Lexer::new(ok).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(semantic::validate(&module).is_ok());
    }

    #[test]
    fn except_handler_variable_is_declared_as_message_string() {
        // The handler variable binds the exception message (Str), not the
        // exception object; declaring it Any let `e.field` pass check and
        // fail at build. It must now fail at check, while string use works.
        use crate::semantic;
        let bad = r#"class MyError(ValueError) { var held: int = 0; } fn work() { try { raise MyError("x"); } except MyError as e { print(e.held); } } fn main() {}"#;
        let module = Parser::new(Lexer::new(bad).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let err = semantic::validate(&module).unwrap_err();
        assert!(
            err.iter().any(|d| d.message.contains("no member 'held'")),
            "{:?}",
            err.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
        let ok = r#"fn work() { try { raise ValueError("bad"); } except ValueError as e { print(e); } } fn main() {}"#;
        let module = Parser::new(Lexer::new(ok).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(semantic::validate(&module).is_ok());
    }

    #[test]
    fn parses_typed_except_alias_else_finally_and_raise() {
        let src = r#"fn work() { try { raise ValueError("bad"); } except ValueError as err { print(err); } else { print("ok"); } finally { print("cleanup"); } }"#;
        let m = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let crate::ast::Item::Function(f) = &m.items[0] else {
            panic!("expected function")
        };
        let Stmt::Try {
            handlers,
            else_body,
            finally_body,
            ..
        } = &f.body[0]
        else {
            panic!("expected try")
        };
        assert_eq!(handlers.len(), 1);
        assert_eq!(handlers[0].name.as_deref(), Some("err"));
        assert_eq!(else_body.len(), 1);
        assert_eq!(finally_body.len(), 1);
    }

    #[test]
    fn rejects_try_without_except_or_finally() {
        let result = Parser::new(
            Lexer::new("fn main() { try { print(1); } }")
                .tokenize()
                .unwrap(),
        )
        .parse_module();
        assert!(result.is_err());
    }

    #[test]
    fn parses_ternary_conditional_expression() {
        let src = r#"fn main() { var x: int = 1 if true else 2; }"#;
        let m = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let crate::ast::Item::Function(f) = &m.items[0] else {
            panic!("expected function")
        };
        let Stmt::Var(decl) = &f.body[0] else {
            panic!("expected var")
        };
        assert!(matches!(decl.value, Some(crate::ast::Expr::Ternary { .. })));
        assert!(crate::semantic::validate(&m).is_ok());
    }

    #[test]
    fn ternary_does_not_swallow_following_if_statement_on_next_line() {
        let src = "fn main() {\n    var x: int = 1;\n    if true { x = 2; }\n}";
        let m = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let crate::ast::Item::Function(f) = &m.items[0] else {
            panic!("expected function")
        };
        assert!(matches!(f.body[1], Stmt::If { .. }));
    }

    #[test]
    fn with_desugars_to_try_with_exit_protocol() {
        let src = r#"fn main() { with make() as m { print(m); } }"#;
        let m = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let crate::ast::Item::Function(f) = &m.items[0] else {
            panic!("expected function")
        };
        let Stmt::Block(stmts) = &f.body[0] else {
            panic!("expected desugared block")
        };
        // tmp, entered flag, exited flag, then the try/except/finally.
        assert_eq!(stmts.len(), 4);
        assert!(matches!(
            &stmts[3],
            Stmt::Try {
                handlers,
                finally_body,
                ..
            } if handlers.len() == 1 && !finally_body.is_empty()
        ));
    }

    #[test]
    fn semantic_accepts_with_manager_and_ternary() {
        let src = r#"
            class Guard {
                var log: List<str>;
                fn __init__(self) { self.log = []; }
                fn __enter__(self) -> Guard { return self; }
                fn __exit__(self, exc: any) -> bool { return false; }
            }
            fn main() {
                var g = Guard();
                with g as bound { print(bound); }
                var label: str = "cls" if true else "clear";
                print(label);
            }
        "#;
        let m = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(crate::semantic::validate(&m).is_ok());
    }
}

#[cfg(test)]
mod typed_hir_materialization_tests {
    use crate::{lexer::Lexer, parser::Parser, typed_hir};
    #[test]
    fn typed_hir_materializes_assignments_and_exception_statements() {
        let source = r#"fn work() { var value: int = 1; value += 2; try { raise ValueError("bad"); } except ValueError as error { print(error); } finally { print("done"); } }"#;
        let parsed = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let hir = typed_hir::lower(&parsed);
        assert!(hir.diagnostics.is_empty(), "{:?}", hir.diagnostics);
        let rebuilt = typed_hir::materialize_ast(&hir).unwrap();
        let Item::Function(function) = &rebuilt.items[0] else {
            panic!("expected function")
        };
        assert!(
            matches!(function.body.get(1),Some(crate::ast::Stmt::Expr(crate::ast::Expr::Assign{op,..})) if op=="+=")
        );
        assert!(
            matches!(function.body.get(2),Some(crate::ast::Stmt::Try{handlers,..}) if handlers.len()==1&&handlers[0].name.as_deref()==Some("error"))
        );
    }
    use crate::ast::Item;

    #[test]
    fn getattr_fallback_lowers_unknown_members_to_a_call() {
        // Python `__getattr__`: unknown member reads on a class that
        // defines `fn __getattr__(self, name: str) -> T` type-check and
        // lower to `recv.__getattr__("name")`; declared fields win.
        let source = r#"class Bag { var title: str; fn __init__(self) { self.title = "declared"; } fn __getattr__(self, name: str) -> str { return "dyn:" + name; } } fn main() { var b = Bag(); var a: str = b.title; var c: str = b.missing; print(a); print(c); }"#;
        let parsed = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(crate::semantic::validate(&parsed).is_ok());
        let hir = typed_hir::lower(&parsed);
        assert!(hir.diagnostics.is_empty(), "{:?}", hir.diagnostics);
        let rebuilt = typed_hir::materialize_ast(&hir).unwrap();
        let text = format!("{:?}", rebuilt.items);
        assert!(
            text.contains("__getattr__"),
            "unknown member must lower to a __getattr__ call: {text}"
        );
        // Without `__getattr__`, the same access stays an error.
        let bare = r#"class Bag2 { var title: str; fn __init__(self) { self.title = "x"; } } fn main() { var b = Bag2(); print(b.missing); }"#;
        let parsed2 = Parser::new(Lexer::new(bare).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(crate::semantic::validate(&parsed2).is_err());
    }
}

#[cfg(test)]
mod typed_class_hir_tests {
    use crate::{
        lexer::Lexer,
        parser::Parser,
        typed_hir::{self, Type, TypedExprKind, TypedStmt},
    };

    #[test]
    fn typed_classes_keep_layout_and_resolve_receiver_field_types() {
        let source = r#"
            class Base { var value: int; fn read(self) -> int { return self.value; } }
            class Child(Base) { fn read(self) -> int { return self.value + 1; } }
            fn main() {}
        "#;
        let parsed = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let hir = typed_hir::lower(&parsed);
        assert!(hir.diagnostics.is_empty(), "{:?}", hir.diagnostics);
        let base = hir.classes.iter().find(|c| c.name == "Base").unwrap();
        let child = hir.classes.iter().find(|c| c.name == "Child").unwrap();
        assert_eq!(base.instance_size, 8);
        assert_eq!(base.field_offsets.get("value"), Some(&0));
        assert_eq!(child.field_offsets.get("value"), Some(&0));
        assert_eq!(child.method_slots.get("read"), Some(&0));
        assert_eq!(child.vtable[0].implementation_class, "Child");
        let read = &base.methods[0];
        assert_eq!(read.params[0].1, Type::Class("Base".into()));
        assert!(
            matches!(&read.typed_body[0],TypedStmt::Return(Some(expr)) if expr.ty==Type::Int && matches!(expr.kind,TypedExprKind::Member{..}))
        );
    }
    #[test]
    fn native_class_model_is_derived_from_typed_hir_layout() {
        let source = r#"
            class Node { var value: int; var next: Node?; fn get(self) -> int { return self.value; } }
            class Leaf(Node) { fn get(self) -> int { return self.value + 1; } }
            fn main() {}
        "#;
        let parsed = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let hir = typed_hir::lower(&parsed);
        assert!(hir.diagnostics.is_empty(), "{:?}", hir.diagnostics);
        let model = crate::class_model::ClassModel::from_typed_hir(&hir).unwrap();
        let node = &model.classes["Node"];
        let leaf = &model.classes["Leaf"];
        assert_eq!(node.instance_size, 16);
        assert_eq!(node.field_offsets.get("value"), Some(&0));
        assert_eq!(node.field_offsets.get("next"), Some(&8));
        assert_eq!(node.pointer_offsets, vec![8]);
        assert_eq!(leaf.field_offsets, node.field_offsets);
        assert_eq!(leaf.vtable[0].implementation_class, "Leaf");
        assert_eq!(leaf.methods.get("get"), Some(&0));
    }

    #[test]
    fn typed_class_constructor_and_method_calls_keep_concrete_types() {
        let source = r#"
            class Box {
                var value: int;
                fn __init__(self, value: int) { self.value = value; }
                fn get(self) -> int { return self.value; }
            }
            fn main() { let box = Box(42); let result = box.get(); }
        "#;
        let parsed = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let hir = typed_hir::lower(&parsed);
        assert!(hir.diagnostics.is_empty(), "{:?}", hir.diagnostics);
        let main = hir.functions.iter().find(|f| f.name == "main").unwrap();
        assert!(
            matches!(&main.typed_body[0],TypedStmt::Var{ty:Type::Class(name),..} if name=="Box")
        );
        assert!(matches!(
            &main.typed_body[1],
            TypedStmt::Var { ty: Type::Int, .. }
        ));
    }

    #[test]
    fn generic_method_result_substitutes_arguments_for_member_access() {
        // `var r = box.echo(item)` must infer r: Item (the substituted
        // type argument), not the abstract T, so `r.v()` checks.
        let source = r#"
            class Item { fn v(self) -> int { return 9; } }
            class Box { fn echo<T>(self, value: T) -> T { return value; } }
            fn main() { var it = Item(); var r = Box().echo(it); print(r.v()); }
        "#;
        let parsed = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(crate::semantic::validate(&parsed).is_ok());
        let hir = typed_hir::lower(&parsed);
        assert!(hir.diagnostics.is_empty(), "{:?}", hir.diagnostics);
    }

    #[test]
    fn unannotated_top_level_var_infers_global_type_from_initializer() {
        // `var s = Box()` at top level must give s the concrete class
        // type (mirroring local inference), so member calls in main
        // check exactly like the annotated spelling.
        let source = r#"
            class Box { fn echo(self, value: int) -> int { return value; } }
            var s = Box();
            fn main() { print(s.echo(1)); }
        "#;
        let parsed = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        assert!(crate::semantic::validate(&parsed).is_ok());
    }

    fn lower_diagnostics(source: &str) -> Vec<String> {
        let parsed = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        typed_hir::lower(&parsed).diagnostics
    }

    #[test]
    fn indexing_an_erased_generic_payload_lowers_dynamically() {
        // `get() -> T` erases to `Any` in Typed-HIR. Indexing (and
        // index-assigning) it directly dispatches on runtime tags at
        // codegen, so check == build == run; bind-first remains the
        // statically-typed spelling.
        let cls = r#"
            class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } fn get(self) -> T { return self.v; } }
        "#;
        for body in [
            "fn main() { var b = Box<List<int>>([1]); print(b.get()[0]); }",
            "fn main() { var b = Box<List<int>>([1]); print(b.v[0]); }",
            "fn main() { var b = Box<List<int>>([1]); b.get()[0] = 9; }",
            "fn main() { var b = Box<List<int>>([1]); b.get()[0] += 9; }",
            "fn main() { var b = Box<List<int>>([1]); var xs: List<int> = b.get(); print(xs[0]); }",
        ] {
            let diags = lower_diagnostics(&format!("{cls}{body}"));
            assert!(diags.is_empty(), "body={body} diags={diags:?}");
        }
    }

    #[test]
    fn iterating_an_erased_generic_payload_lowers_dynamically() {
        let source = r#"
            class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } fn get(self) -> T { return self.v; } }
            fn main() {
                var b = Box<List<int>>([1]);
                for x in b.get() { print(x); }
            }
        "#;
        let diags = lower_diagnostics(source);
        assert!(diags.is_empty(), "diags={diags:?}");
    }

    #[test]
    fn any_typed_forms_are_rejected_at_lowering() {
        // Sweep regressions: forms whose types are only known
        // dynamically (`any`, erased generic payloads, raw function
        // values) must fail at HIR lowering so that check, build and
        // run all reject identically, instead of passing `check`
        // and dying in codegen with a generic lowering error.
        // Member access on `any`, calling an `any`/indexed callee and
        // inferred collections of functions are SUPPORTED now (see
        // `dynamic_any_forms_lower_cleanly` below); the remaining
        // fail-closed forms still reject here with bind-first help.
        let cases: &[(&str, &str)] = &[
            (
                "index_any_index",
                "fn main() { var a: any = 0; var xs = [1, 2]; print(xs[a]); }",
            ),
            (
                "range_any_bound",
                "fn main() { var a: any = 1; for i in a..3 { print(i); } }",
            ),
            (
                "range_builtin_any_bound",
                "fn main() { var a: any = 1; var r = range(a, 3); print(r[0]); }",
            ),
            (
                "print_function",
                "fn one(x: int) -> int { return x + 1; } fn main() { print(one); }",
            ),
            (
                "map_float_key",
                "fn main() { var m: Map<float, int> = {1.5: 2}; print(m[1.5]); }",
            ),
            (
                "map_bool_key",
                "fn main() { var m: Map<bool, int> = {true: 1}; print(m[true]); }",
            ),
            (
                "map_any_key",
                "fn main() { var m: Map<any, int> = {1: 2}; print(m[1]); }",
            ),
        ];
        let expectations: &[&str] = &[
            "cannot index with a value of type any",
            "range bounds of type any",
            "range() bounds of type any",
            "print() cannot print a function value directly",
            "map keys must be int or str",
            "map keys must be int or str",
            "map keys of type any are not supported",
        ];
        assert_eq!(cases.len(), expectations.len());
        for ((name, source), expect) in cases.iter().zip(expectations) {
            let diags = lower_diagnostics(source);
            assert!(
                diags.iter().any(|d| d.contains(expect)),
                "case={name} expect={expect:?} diags={diags:?}"
            );
        }
    }

    #[test]
    fn dynamic_any_forms_lower_cleanly() {
        // Dynamic `any` is supported end-to-end (member read/write,
        // method call, calling a stored/indexed fn, inferred
        // collections of functions): these forms must lower without
        // diagnostics instead of failing closed at HIR lowering.
        for source in [
            "fn main() { var a: any = 1; print(a.value); }",
            "fn one(x: int) -> int { return x + 1; } fn main() { var fns: List<any> = [one]; print(fns[0](21)); }",
            "fn one(x: int) -> int { return x + 1; } fn main() { var g: any = one; print(g(21)); }",
            "fn one(x: int) -> int { return x + 1; } fn two(x: int) -> int { return x + 2; } fn main() { var fns = [one, two]; print(len(fns)); }",
            "class K { var v: int = 0; fn im(self, x: int) -> int { return self.v + x; } } fn main() { var a: any = K(); print(a.im(1)); }",
            // Regression: plain assignment to an `any` slot must not
            // narrow the env type to the RHS — the slot stays boxed,
            // so a later call must dispatch dynamically (calling the
            // boxed pointer as a raw Function address segfaulted).
            "fn inc(x: int) -> int { return x + 1; } fn main() { var g: any = None; g = inc; print(g(41)); }",
            "var g: any = None; fn inc(x: int) -> int { return x + 1; } fn main() { g = inc; print(g(41)); }",
            "fn inc(x: int) -> int { return x + 1; } fn main() { var g: any = None; if true { g = inc; } print(g(41)); }",
        ] {
            let diags = lower_diagnostics(source);
            assert!(diags.is_empty(), "source={source} diags={diags:?}");
        }
    }

    #[test]
    fn any_compound_assignment_lowers_cleanly() {
        // Compound assignment on `any` slots (local, field, indexed
        // element, erased generic field, declared-`any` global) lowers
        // dynamically through the runtime binary op instead of being
        // rejected; matrix 31j verifies run == build output.
        for source in [
            "fn main() { var a: any = 1; a += 2; print(a); }",
            "fn main() { var a: any = \"x\"; a += \"y\"; a = 1; a *= 3; print(a); }",
            "class C { var v: any; fn __init__(self) { self.v = 1; } } fn main() { var c = C(); c.v += 2; print(c.v); }",
            "fn main() { var xs: List<any> = [1, 2]; xs[0] += 10; print(xs); }",
            "class Box<T> { var v: T; fn __init__(self, v: T) { self.v = v; } fn get(self) -> T { return self.v; } } fn main() { var b: Box<int> = Box(1); b.v += 2; print(b.get()); }",
            "var g: any = 1; fn main() { g = \"x\"; g += \"y\"; print(g); }",
        ] {
            let diags = lower_diagnostics(source);
            assert!(diags.is_empty(), "source={source} diags={diags:?}");
        }
    }

    #[test]
    fn widened_collections_and_generic_map_templates_lower_cleanly() {
        // Annotated `List<any>` storage and call arguments widen
        // `List<Function>` values instead of rejecting them, and a
        // generic map template (`Map<K, ...>`) defers its key check
        // to specialization.
        for source in [
            "fn dbl(x: int) -> int { return x * 2; } fn main() { var fns: List<any> = [dbl]; print(len(fns)); }",
            "fn dbl(x: int) -> int { return x * 2; } fn take(fs: List<any>) { print(len(fs)); } fn main() { take([dbl]); }",
            "fn dbl(x: int) -> int { return x * 2; } fn main() { var fns: List<any> = []; fns = [dbl]; print(len(fns)); }",
            "fn build<K>(k: K) -> int { var m = {k: 7}; return m[k]; } fn main() { print(build(\"x\")); }",
            "fn build<K>(k: K) -> int { var m = {k: 7}; return m[k]; } fn main() { print(build(3)); }",
        ] {
            let diags = lower_diagnostics(source);
            assert!(diags.is_empty(), "source={source} diags={diags:?}");
        }
        // A float instantiation of the same template is rejected by
        // specialization validation (which `check` also runs), not
        // by template lowering.
        let diags = lower_diagnostics(
            "fn build<K>(k: K) -> int { var m = {k: 7}; return m[k]; } fn main() { print(build(1.5)); }",
        );
        assert!(
            diags.is_empty(),
            "template must lower; specialization rejects later: {diags:?}"
        );
    }

    #[test]
    fn class_gc_layout_traces_native_collections_and_class_references() {
        let source = r#"
            class Child { var value: int; }
            class Owner { var items: List<int>; var child: Child; var maybe_child: Child?; var by_id: Map<int, Child>; var dynamic: any; }
        "#;
        let parsed = Parser::new(Lexer::new(source).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let model = crate::class_model::ClassModel::build(&parsed).unwrap();
        let owner = &model.classes["Owner"];
        assert_eq!(owner.pointer_offsets, vec![0, 8, 16, 24, 32]);
    }

    fn parse_and_validate(src: &str) -> Result<(), String> {
        let tokens = Lexer::new(src).tokenize().map_err(|e| format!("{e:?}"))?;
        let module = Parser::new(tokens).parse_module().map_err(|es| {
            format!(
                "parse: {}",
                es.iter()
                    .map(|d| d.message.clone())
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        })?;
        crate::semantic::validate(&module).map_err(|ds| {
            ds.iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    #[test]
    fn extern_fn_parses_with_link_and_as() {
        let src = r#"
            extern fn sqlite3_open(filename: str, pp_db: ptr) -> int link "sqlite3"
            extern fn renamed(x: i32) -> f32 link "mylib" as "c_renamed"
            fn main() { }
        "#;
        let tokens = Lexer::new(src).tokenize().unwrap();
        let module = Parser::new(tokens).parse_module().unwrap();
        assert_eq!(module.items.len(), 3);
        match &module.items[0] {
            crate::ast::Item::Function(f) => {
                assert!(f.is_extern);
                assert_eq!(f.extern_lib.as_deref(), Some("sqlite3"));
                assert_eq!(f.extern_name, None);
                assert_eq!(f.params.len(), 2);
                assert!(f.body.is_empty());
            }
            other => panic!("expected extern function, got {other:?}"),
        }
        match &module.items[1] {
            crate::ast::Item::Function(f) => {
                assert!(f.is_extern);
                assert_eq!(f.extern_lib.as_deref(), Some("mylib"));
                assert_eq!(f.extern_name.as_deref(), Some("c_renamed"));
            }
            other => panic!("expected extern function, got {other:?}"),
        }
        assert!(parse_and_validate(src).is_ok());
    }

    #[test]
    fn extern_fn_rejects_non_scalar_and_class_signatures() {
        // Collection parameter: not marshalable across the C boundary.
        let err =
            parse_and_validate("extern fn bad(xs: List<int>) -> int link \"x\" fn main() { }")
                .unwrap_err();
        assert!(err.contains("scalar FFI type"), "got: {err}");
        // Class-typed return.
        let err =
            parse_and_validate("extern fn bad() -> Widget link \"x\" fn main() { }").unwrap_err();
        assert!(err.contains("scalar FFI type"), "got: {err}");
        // Parameter without a type cannot be marshaled.
        let err =
            parse_and_validate("extern fn bad(x) -> int link \"x\" fn main() { }").unwrap_err();
        assert!(err.contains("scalar FFI type"), "got: {err}");
    }

    #[test]
    fn extern_fn_rejects_defaults_and_class_body() {
        let tokens = Lexer::new("extern fn bad(x: int = 1) -> int link \"x\"")
            .tokenize()
            .unwrap();
        let err = Parser::new(tokens).parse_module().unwrap_err();
        let err_text = err
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            err_text.contains("cannot have default values"),
            "got: {err_text}"
        );
        // extern inside a class is rejected by semantic validation
        // (parser may accept the syntax inside class bodies; the error
        // must name the restriction either way).
        let src = "class C { extern fn m(x: int) -> int link \"x\" } fn main() { }";
        let tokens = Lexer::new(src).tokenize().unwrap();
        match Parser::new(tokens).parse_module() {
            Err(es) => {
                let text = es
                    .iter()
                    .map(|d| d.message.clone())
                    .collect::<Vec<_>>()
                    .join(" ");
                assert!(
                    text.contains("extern"),
                    "parse error must mention extern: {text}"
                );
            }
            Ok(module) => {
                let err = crate::semantic::validate(&module)
                    .map_err(|ds| {
                        ds.iter()
                            .map(|d| d.message.clone())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_err();
                assert!(err.contains("extern"), "got: {err}");
            }
        }
    }

    #[test]
    fn ffi_and_process_builtins_are_catalogued() {
        for name in [
            "ffi_null",
            "ffi_alloc_int",
            "ffi_alloc_ptr",
            "ffi_alloc_bytes",
            "ffi_free",
            "ffi_load_int",
            "ffi_store_int",
            "ffi_load_ptr",
            "ffi_store_ptr",
            "ffi_read_cstr",
            "ffi_write_cstr",
            "ffi_cast_ptr",
            "ffi_cast_int",
            "addr_of",
            "os_exec_argv",
            "os_popen_argv",
            "os_spawn_argv",
            "os_process_read_line",
            "os_process_write",
            "os_process_wait",
            "os_process_kill",
            "file_read_bytes",
            "file_write_bytes",
            "bytes_to_str_lossy",
        ] {
            assert!(crate::stdlib::is_builtin(name), "missing builtin {name}");
        }
    }
}

#[cfg(test)]
mod closure_call_regression_tests {
    use crate::{lexer::Lexer, parser::Parser, semantic};

    fn parse(src: &str) -> crate::ast::Module {
        let tokens = Lexer::new(src).tokenize().unwrap();
        Parser::new(tokens).parse_module().unwrap()
    }

    fn check(src: &str) -> Result<(), Vec<crate::diagnostic::Diagnostic>> {
        semantic::validate(&parse(src))
    }

    fn lower_diagnostics(src: &str) -> Vec<String> {
        crate::typed_hir::lower(&parse(src)).diagnostics
    }

    #[test]
    fn dot_call_on_plain_fn_lambda_and_fn_expr_checks() {
        // Regression: `.call` arity heuristic must accept plain
        // functions (not only lambdas / bound methods).
        let src = r#"
            fn add1(x: int) -> int { return x + 1; }
            fn add2(a: int, b: int) -> int { return a + b; }
            fn zero() -> int { return 7; }
            fn main() {
                print(add1.call(41));
                print(add2.call(20, 22));
                print(zero.call());
                var g = lambda x: x * 3;
                print(g.call(14));
                var h = fn(x: int) -> int { return x - 1; };
                print(h.call(43));
            }
        "#;
        assert!(check(src).is_ok(), "{:?}", check(src).err());
        assert!(lower_diagnostics(src).is_empty());
    }

    #[test]
    fn dot_call_rejects_wrong_arity() {
        let src = r#"
            fn add1(x: int) -> int { return x + 1; }
            fn main() { print(add1.call(1, 2)); }
        "#;
        assert!(check(src).is_err());
    }

    #[test]
    fn nested_lambda_captures_outer_param_in_binary_op() {
        let src = r#"
            fn main() {
                var outer = lambda a: lambda b: a + b;
                print(outer(10)(32));
                var mul = lambda a: lambda b: a * b;
                print(mul(6)(7));
                var sub = lambda a: lambda b: a - b;
                print(sub(50)(8));
            }
        "#;
        assert!(check(src).is_ok(), "{:?}", check(src).err());
        assert!(lower_diagnostics(src).is_empty());
    }

    #[test]
    fn nested_fn_and_lambda_self_recursion_check() {
        let src = r#"
            fn outer() -> int {
                fn fact(n: int) -> int {
                    if n <= 1 { return 1; }
                    return n * fact(n - 1);
                }
                return fact(6);
            }
            fn main() {
                print(outer());
                var fib = fn(n: int) -> int { if n < 2 { return n; } return fib(n - 1) + fib(n - 2); };
                print(fib(10));
            }
        "#;
        assert!(check(src).is_ok(), "{:?}", check(src).err());
        assert!(lower_diagnostics(src).is_empty());
    }

    #[test]
    fn generic_direct_call_with_any_argument_lowers_cleanly() {
        // Regression: a generic called with an `any` argument must go
        // through the concrete specialization signature (not the
        // placeholder `T` signature), at both lowering and link time.
        // The build+run half is covered by examples/closures.swpl
        // in scripts/check-all.sh.
        let src = r#"
            fn id2<T>(x: T) -> T { return x; }
            fn wrap(x: any) -> any { return id2(x); }
            fn main() {
                var xs: List<any> = [42];
                print(wrap(42));
                print(id2(xs[0]));
                print(id2(42));
                print(id2("hi"));
            }
        "#;
        assert!(check(src).is_ok(), "{:?}", check(src).err());
        assert!(lower_diagnostics(src).is_empty());
    }

    #[test]
    fn closures_example_file_checks_and_documents_snapshot_semantics() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/closures.swpl");
        let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        assert!(src.contains("CLOSURES_OK"));
        assert!(src.contains("DOCUMENTED DIVERGENCE"));
        assert!(check(&src).is_ok(), "{:?}", check(&src).err());
        assert!(lower_diagnostics(&src).is_empty());
    }
}

#[cfg(test)]
mod comparison_evaluation_regression_tests {
    use crate::typed_hir::{TypedExprKind, TypedStmt};
    use crate::{lexer::Lexer, parser::Parser};

    fn lowered_main_var_kind(src: &str) -> TypedExprKind {
        let parsed = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let lowered = crate::typed_hir::lower(&parsed);
        assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
        let main = lowered
            .functions
            .iter()
            .find(|f| f.name == "main")
            .expect("main function");
        match &main.typed_body[0] {
            TypedStmt::Var {
                value: Some(expr), ..
            } => expr.kind.clone(),
            other => panic!("expected a var with a value, got {other:?}"),
        }
    }

    #[test]
    fn single_comparison_lowers_without_duplicated_operands() {
        // Regression: every comparison is a ChainCompare in the AST, and
        // the typed lowering wrapped even a lone comparison in
        // `If { cond: cmp, then: cmp }`, evaluating side-effecting
        // operands twice -- `assert(pop_at(xs, 0) == 0)` popped twice,
        // an sqlite INSERT inside `==` ran twice, `sqlite3_close`
        // failed on the second evaluation. A lone comparison must
        // lower to the comparison Binary itself (evaluated once).
        let kind = lowered_main_var_kind(
            "fn next() -> int { return 1; } fn main() { var b: bool = next() == 1; }",
        );
        assert!(
            matches!(kind, TypedExprKind::Binary { .. }),
            "lone comparison must lower to a plain Binary, got {kind:?}"
        );
    }

    #[test]
    fn chained_comparison_innermost_then_is_true_literal() {
        // The deepest If's then-branch must be the literal `True`
        // (reaching it means the last comparison already held), not a
        // clone of the comparison, which would evaluate its operands
        // a second time.
        let kind = lowered_main_var_kind("fn main() { var b: bool = 1 < 2 < 3; }");
        match kind {
            TypedExprKind::If { then_branch, .. } => match then_branch.kind {
                TypedExprKind::If {
                    then_branch: inner, ..
                } => assert!(
                    matches!(
                        inner.kind,
                        TypedExprKind::Literal(crate::ast::Literal::Bool(true))
                    ),
                    "innermost then-branch must be literal True, got {:?}",
                    inner.kind
                ),
                other => panic!("expected nested If, got {other:?}"),
            },
            other => panic!("expected an If chain, got {other:?}"),
        }
    }

    #[test]
    fn single_comparison_dispatches_to_dunder_eq() {
        // `x == y` on a class defining `__eq__` must lower to a call
        // to `__eq__` (Python semantics), not an identity comparison:
        // every comparison arrives as a ChainCompare, whose lowering
        // used to skip dunder dispatch entirely, so e.g.
        // `timedelta(0) == timedelta(0)` was false.
        let kind = lowered_main_var_kind(
            "class T { var v: int; fn __init__(self, v: int) { self.v = v; } \
             fn __eq__(self, other: T) -> bool { return self.v == other.v; } } \
             fn main() { var b: bool = T(1) == T(1); }",
        );
        assert!(
            matches!(kind, TypedExprKind::Call { .. }),
            "__eq__ comparison must lower to a call, got {kind:?}"
        );
    }
}
