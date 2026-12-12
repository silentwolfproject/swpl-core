#[cfg(test)]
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
    fn rejects_parameterized_base_until_specialization_is_supported() {
        let src = r#"class Base<T> {} class Child(Base<int>) {} fn main() {}"#;
        let module = Parser::new(Lexer::new(src).tokenize().unwrap())
            .parse_module()
            .unwrap();
        let errors = ClassModel::build(&module).unwrap_err();
        assert!(errors.iter().any(|e| e
            .message
            .contains("generic base-class specialization is not implemented")));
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
mod v07_syntax_foundation_tests {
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
