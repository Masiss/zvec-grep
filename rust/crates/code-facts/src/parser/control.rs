use crate::cfg::LoopTargets;
use crate::lexer::TokenKind;
use crate::sink::EventSink;
use crate::types::*;

use super::Parser;

impl<'a, 's, S: EventSink> Parser<'a, 's, S> {
    pub(crate) fn parse_control_statement(&mut self, decl_ctx: bool, keyword: &str) {
        match keyword {
            "if" => self.parse_if_statement(decl_ctx),
            "while" => self.parse_while_statement(decl_ctx),
            "do" => self.parse_do_while_statement(decl_ctx),
            "for" => self.parse_for_statement(decl_ctx),
            "try" => self.parse_try_statement(decl_ctx),
            "switch" => self.parse_switch_statement(decl_ctx),
            "return" => self.parse_return_statement(),
            "throw" => self.parse_throw_statement(),
            "break" => self.parse_break_continue(true),
            "continue" => self.parse_break_continue(false),
            _ => self.skip_to_end_of_statement(),
        }
    }

    fn parse_parenthesized_expression(&mut self) -> Option<Span> {
        let start = self.peek(0).span;
        if !self.expect_punct("(") {
            return None;
        }
        let expr = self.parse_expression();
        self.expect_punct(")");
        Some(Span::new(start.start, expr.span.end.max(start.end)))
    }

    fn parse_if_statement(&mut self, decl_ctx: bool) {
        let kw = self.bump(); // if
        let pos = self.peek(0).span.start;
        let _ = self.parse_parenthesized_expression();
        let (then_b, else_b, join_b) = if self.caps.cfg {
            let t = self.cfg_alloc(CfgBlockKind::Then, pos);
            let e = self.cfg_alloc(CfgBlockKind::Else, pos);
            let j = self.cfg_alloc(CfgBlockKind::Join, pos);
            (t, e, j)
        } else {
            (None, None, None)
        };
        if let (Some(then_b), Some(else_b)) = (then_b, else_b) {
            self.cfg_edge_from_current(then_b, CfgEdgeKind::True, pos);
            self.cfg_edge_from_current(else_b, CfgEdgeKind::False, pos);
        }
        let mut then_end = None;
        let mut else_end = None;
        if let Some(then_b) = then_b {
            self.cfg_set_current(Some(then_b));
        }
        self.parse_statement(decl_ctx);
        if then_b.is_some() {
            then_end = self.cfg_current();
        }
        if self.eat_ident("else") {
            if let Some(else_b) = else_b {
                self.cfg_set_current(Some(else_b));
            }
            self.parse_statement(decl_ctx);
            if else_b.is_some() {
                else_end = self.cfg_current();
            }
        } else if let Some(else_b) = else_b {
            else_end = Some(else_b);
        }
        if let Some(join_b) = join_b {
            let mut reachable = false;
            if let Some(then_end) = then_end {
                self.cfg_edge_between(then_end, join_b, CfgEdgeKind::Fallthrough, pos);
                reachable = true;
            }
            if let Some(else_end) = else_end {
                self.cfg_edge_between(else_end, join_b, CfgEdgeKind::Fallthrough, pos);
                reachable = true;
            }
            self.cfg_set_current(reachable.then_some(join_b));
        }
        self.cfg_mark(kw.span.end);
    }

    fn parse_while_statement(&mut self, decl_ctx: bool) {
        self.bump(); // while
        let pos = self.peek(0).span.start;
        let (cond_b, body_b, exit_b) =
            self.loop_blocks(pos, CfgBlockKind::WhileCond, CfgBlockKind::WhileBody);
        let _ = self.parse_parenthesized_expression();
        if let Some(body_b) = body_b {
            self.cfg_edge_between(cond_b.unwrap_or(0), body_b, CfgEdgeKind::True, pos);
            if let Some(exit) = exit_b {
                self.cfg_edge_between(cond_b.unwrap_or(0), exit, CfgEdgeKind::False, pos);
            }
            self.cfg_push_loop(LoopTargets {
                break_target: exit_b.unwrap_or(0),
                continue_target: cond_b.unwrap_or(0),
            });
            self.cfg_set_current(Some(body_b));
        }
        self.parse_statement(decl_ctx);
        if let Some(body_b) = body_b {
            if let Some(end) = self.cfg_current()
                && let Some(cond_b) = cond_b
            {
                self.cfg_edge_between(end, cond_b, CfgEdgeKind::Back, self.previous_end());
            }
            self.cfg_pop_loop();
            self.cfg_set_current(exit_b);
            let _ = body_b;
        }
    }

    fn parse_do_while_statement(&mut self, decl_ctx: bool) {
        self.bump(); // do
        let pos = self.peek(0).span.start;
        let (body_b, cond_b, exit_b) = if self.caps.cfg {
            (
                self.cfg_alloc(CfgBlockKind::WhileBody, pos),
                self.cfg_alloc(CfgBlockKind::WhileCond, pos),
                self.cfg_alloc(CfgBlockKind::LoopExit, pos),
            )
        } else {
            (None, None, None)
        };
        if let Some(body_b) = body_b {
            self.cfg_edge_from_current(body_b, CfgEdgeKind::Fallthrough, pos);
            self.cfg_push_loop(LoopTargets {
                break_target: exit_b.unwrap_or(0),
                continue_target: cond_b.unwrap_or(0),
            });
            self.cfg_set_current(Some(body_b));
        }
        self.parse_statement(decl_ctx);
        if let Some(body_b) = body_b {
            if let (Some(end), Some(cond_b)) = (self.cfg_current(), cond_b) {
                self.cfg_edge_between(end, cond_b, CfgEdgeKind::Fallthrough, self.previous_end());
            }
            let _ = body_b;
        }
        self.eat_ident("while");
        let cond_pos = self.peek(0).span.start;
        let _ = self.parse_parenthesized_expression();
        if let (Some(body_b), Some(cond_b), Some(exit_b)) = (body_b, cond_b, exit_b) {
            self.cfg_edge_between(cond_b, body_b, CfgEdgeKind::Back, cond_pos);
            self.cfg_edge_between(cond_b, exit_b, CfgEdgeKind::False, cond_pos);
            self.cfg_pop_loop();
            self.cfg_set_current(Some(exit_b));
        }
        self.skip_semicolon();
    }

    fn loop_blocks(
        &mut self,
        pos: u32,
        cond_kind: CfgBlockKind,
        body_kind: CfgBlockKind,
    ) -> (Option<u32>, Option<u32>, Option<u32>) {
        if !self.caps.cfg {
            return (None, None, None);
        }
        let cond_b = self.cfg_alloc(cond_kind, pos);
        let body_b = self.cfg_alloc(body_kind, pos);
        let exit_b = self.cfg_alloc(CfgBlockKind::LoopExit, pos);
        if let Some(cond_b) = cond_b {
            self.cfg_edge_from_current(cond_b, CfgEdgeKind::Fallthrough, pos);
        }
        (cond_b, body_b, exit_b)
    }

    fn for_header_has_in_of(&self) -> bool {
        let mut idx = self.pos;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut brace = 0usize;
        let mut steps = 0usize;
        while idx < self.tokens.len() && steps < 256 {
            let token = self.tokens[idx];
            if token.kind == TokenKind::Eof {
                return false;
            }
            let text = self.token_text(token);
            if token.kind == TokenKind::Punct {
                match text {
                    "(" => paren += 1,
                    ")" => {
                        if paren == 0 {
                            return false;
                        }
                        paren -= 1;
                        if paren == 0 && bracket == 0 && brace == 0 {
                            return false;
                        }
                    }
                    "[" => bracket += 1,
                    "]" => bracket = bracket.saturating_sub(1),
                    "{" => brace += 1,
                    "}" => brace = brace.saturating_sub(1),
                    ";" if paren == 0 && bracket == 0 && brace == 0 => return false,
                    _ => {}
                }
            }
            if paren == 0
                && bracket == 0
                && brace == 0
                && token.kind == TokenKind::Ident
                && matches!(text, "in" | "of")
            {
                return true;
            }
            idx += 1;
            steps += 1;
        }
        false
    }

    fn parse_expression_list(&mut self) {
        loop {
            let before = self.pos;
            let _ = self.parse_expression();
            if self.at_punct(",") {
                self.bump();
                if self.at_punct(";") || self.at_punct(")") {
                    break;
                }
                continue;
            }
            if self.pos == before {
                break;
            }
            break;
        }
    }

    fn parse_for_statement(&mut self, decl_ctx: bool) {
        let kw = self.bump(); // for
        self.eat_ident("await");
        let pos = self.peek(0).span.start;
        if !self.expect_punct("(") {
            self.skip_to_end_of_statement();
            return;
        }
        let mut is_for_in_of = false;
        let mut header_kind = None;
        if self.at_ident("const") || self.at_ident("let") || self.at_ident("var") {
            let kind = match self.token_text(self.peek(0)) {
                "var" => BindingKind::Var,
                "let" => BindingKind::Let,
                _ => BindingKind::Const,
            };
            header_kind = Some(kind);
            self.bump();
            let ctx = super::pattern::PatternContext {
                bind_kind: kind,
                external_var: false,
                stmt_span: self.peek(0).span,
                function_id: None,
            };
            let _ = self.parse_binding_pattern(&ctx);
            self.eat_punct("!");
            self.eat_punct("?");
            if self.at_punct(":") {
                self.skip_type_annotation_until(&["=", ",", ";", ")", "of", "in"], None);
            }
            if self.at_ident("of") || self.at_ident("in") {
                is_for_in_of = true;
                self.bump();
                let _ = self.parse_expression();
                self.expect_punct(")");
            } else {
                if self.eat_punct("=") {
                    let _ = self.parse_expression();
                }
                while self.eat_punct(",") {
                    let _ = self.parse_binding_pattern(&ctx);
                    self.eat_punct("!");
                    self.eat_punct("?");
                    if self.at_punct(":") {
                        self.skip_type_annotation_until(&["=", ",", ";", ")", "of", "in"], None);
                    }
                    if self.eat_punct("=") {
                        let _ = self.parse_expression();
                    }
                }
                self.expect_punct(";");
                if !self.at_punct(";") {
                    self.parse_expression_list();
                }
                self.expect_punct(";");
                if !self.at_punct(")") {
                    self.parse_expression_list();
                }
                self.expect_punct(")");
            }
        } else if self.at_punct(";") {
            self.bump();
            if !self.at_punct(";") {
                self.parse_expression_list();
            }
            self.expect_punct(";");
            if !self.at_punct(")") {
                self.parse_expression_list();
            }
            self.expect_punct(")");
        } else {
            // Expression-initialized for loop or for-in/of without declaration.
            if self.for_header_has_in_of() {
                let mut lhs = self.parse_postfix();
                self.flush_read(&mut lhs);
                if self.at_ident("of") || self.at_ident("in") {
                    is_for_in_of = true;
                    self.bump();
                    let _ = self.parse_expression();
                    self.expect_punct(")");
                } else {
                    self.expect_punct(";");
                    if !self.at_punct(";") {
                        self.parse_expression_list();
                    }
                    self.expect_punct(";");
                    if !self.at_punct(")") {
                        self.parse_expression_list();
                    }
                    self.expect_punct(")");
                }
            } else {
                self.parse_expression_list();
                if self.at_ident("of") || self.at_ident("in") {
                    is_for_in_of = true;
                    self.bump();
                    let _ = self.parse_expression();
                    self.expect_punct(")");
                } else {
                    self.expect_punct(";");
                    if !self.at_punct(";") {
                        self.parse_expression_list();
                    }
                    self.expect_punct(";");
                    if !self.at_punct(")") {
                        self.parse_expression_list();
                    }
                    self.expect_punct(")");
                }
            }
        }
        let _ = (header_kind, kw.span);
        let cfg_blocks = if self.caps.cfg {
            let cond_kind = CfgBlockKind::ForCond;
            let cond_b = self.cfg_alloc(cond_kind, pos);
            let body_b = self.cfg_alloc(CfgBlockKind::ForBody, pos);
            let update_b = if is_for_in_of {
                None
            } else {
                self.cfg_alloc(CfgBlockKind::ForUpdate, pos)
            };
            let exit_b = self.cfg_alloc(CfgBlockKind::LoopExit, pos);
            if let Some(cond_b) = cond_b {
                self.cfg_edge_from_current(cond_b, CfgEdgeKind::Fallthrough, pos);
                if let Some(body_b) = body_b {
                    self.cfg_edge_between(cond_b, body_b, CfgEdgeKind::True, pos);
                }
                if let Some(exit_b) = exit_b {
                    self.cfg_edge_between(cond_b, exit_b, CfgEdgeKind::False, pos);
                }
            }
            (cond_b, body_b, update_b, exit_b)
        } else {
            (None, None, None, None)
        };
        let (cond_b, body_b, update_b, exit_b) = cfg_blocks;
        if let Some(body_b) = body_b {
            self.cfg_push_loop(LoopTargets {
                break_target: exit_b.unwrap_or(0),
                continue_target: update_b.or(cond_b).unwrap_or(0),
            });
            self.cfg_set_current(Some(body_b));
        }
        self.parse_statement(decl_ctx);
        if let Some(body_b) = body_b {
            if let Some(end) = self.cfg_current() {
                if let Some(update_b) = update_b {
                    self.cfg_edge_between(
                        end,
                        update_b,
                        CfgEdgeKind::Fallthrough,
                        self.previous_end(),
                    );
                    if let Some(cond_b) = cond_b {
                        self.cfg_edge_between(
                            update_b,
                            cond_b,
                            CfgEdgeKind::Back,
                            self.previous_end(),
                        );
                    }
                } else if let Some(cond_b) = cond_b {
                    self.cfg_edge_between(end, cond_b, CfgEdgeKind::Back, self.previous_end());
                }
            }
            self.cfg_pop_loop();
            self.cfg_set_current(exit_b);
            let _ = body_b;
        }
    }

    fn parse_try_statement(&mut self, decl_ctx: bool) {
        let kw = self.bump(); // try
        let pos = self.peek(0).span.start;
        let mut catch_b = None;
        let mut finally_b = None;
        let mut join_b = None;
        if self.caps.cfg {
            catch_b = self.cfg_alloc(CfgBlockKind::Catch, pos);
            finally_b = self.cfg_alloc(CfgBlockKind::Finally, pos);
            join_b = self.cfg_alloc(CfgBlockKind::Join, pos);
        }
        let try_b = self.cfg_alloc(CfgBlockKind::Try, pos);
        if let Some(try_b) = try_b {
            self.cfg_edge_from_current(try_b, CfgEdgeKind::Fallthrough, pos);
            self.cfg_set_current(Some(try_b));
            if let Some(cb) = catch_b {
                self.cfg_edge_between(try_b, cb, CfgEdgeKind::Throw, pos);
                self.cfg_push_exception(cb);
            }
        }
        if self.at_punct("{") {
            self.parse_block_statement(decl_ctx);
        }
        let try_end = self.cfg_current();
        if catch_b.is_some() {
            self.cfg_pop_exception();
        }
        let mut catch_end = None;
        if self.eat_ident("catch") {
            if let Some(cb) = catch_b {
                self.cfg_set_current(Some(cb));
            }
            let catch_span = self.peek(0).span;
            self.emit_scope_enter(ScopeKind::Catch, catch_span, None);
            if self.eat_punct("(") {
                let ctx = super::pattern::PatternContext {
                    bind_kind: BindingKind::Catch,
                    external_var: false,
                    stmt_span: self.peek(0).span,
                    function_id: None,
                };
                let _ = self.parse_binding_pattern(&ctx);
                if self.at_punct(":") {
                    self.skip_type_annotation_until(&[")"], None);
                }
                self.eat_punct(")");
            }
            if self.at_punct("{") {
                self.parse_block_statement(decl_ctx);
            }
            self.emit_scope_exit();
            catch_end = self.cfg_current();
        } else if let Some(cb) = catch_b {
            let _ = cb;
        }
        let has_finally = self.at_ident("finally");
        if has_finally {
            self.bump();
            if let Some(fb) = finally_b {
                self.cfg_set_current(Some(fb));
            }
            if self.at_punct("{") {
                self.parse_block_statement(decl_ctx);
            }
        }
        if self.caps.cfg {
            if let (Some(try_end), Some(join_b)) = (try_end, join_b) {
                let _ = try_end;
                let _ = join_b;
            }
            // Normal try path bypasses catch into finally/join; explicit throw
            // edges target catch. If finally exists, both paths flow to it.
            if let Some(fb) = finally_b {
                if let Some(try_end) = try_end {
                    self.cfg_edge_between(
                        try_end,
                        fb,
                        CfgEdgeKind::Fallthrough,
                        self.previous_end(),
                    );
                }
                if let Some(catch_end) = catch_end {
                    self.cfg_edge_between(
                        catch_end,
                        fb,
                        CfgEdgeKind::Fallthrough,
                        self.previous_end(),
                    );
                }
                // finally_b is now the current block (set above if present).
                if self.cfg_current().is_none() {
                    self.cfg_set_current(Some(fb));
                }
            } else if let Some(join_b) = join_b {
                if let Some(try_end) = try_end {
                    self.cfg_edge_between(
                        try_end,
                        join_b,
                        CfgEdgeKind::Fallthrough,
                        self.previous_end(),
                    );
                }
                if let Some(catch_end) = catch_end {
                    self.cfg_edge_between(
                        catch_end,
                        join_b,
                        CfgEdgeKind::Fallthrough,
                        self.previous_end(),
                    );
                }
                self.cfg_set_current(Some(join_b));
            }
            let _ = kw.span;
        }
    }

    fn parse_switch_statement(&mut self, decl_ctx: bool) {
        self.bump(); // switch
        let pos = self.peek(0).span.start;
        let _ = self.parse_parenthesized_expression();
        let _ = self.expect_punct("{");
        let switch_b = if self.caps.cfg {
            self.cfg_alloc(CfgBlockKind::Switch, pos)
        } else {
            None
        };
        let exit_b = if self.caps.cfg {
            self.cfg_alloc(CfgBlockKind::LoopExit, pos)
        } else {
            None
        };
        let outer_loop = self.cfg_loop_targets();
        if let Some(switch_b) = switch_b {
            self.cfg_edge_from_current(switch_b, CfgEdgeKind::Fallthrough, pos);
            self.cfg_push_loop(LoopTargets {
                break_target: exit_b.unwrap_or(0),
                continue_target: outer_loop.map_or(0, |target| target.continue_target),
            });
            self.cfg_set_current(Some(switch_b));
        }
        while !self.halted && !self.at_eof() && !self.at_punct("}") {
            let before = self.pos;
            if self.at_ident("case") || self.at_ident("default") {
                let is_default = self.at_ident("default");
                self.bump();
                if !is_default {
                    let _ = self.parse_expression();
                }
                self.eat_punct(":");
                let case_b = if self.caps.cfg {
                    self.cfg_alloc(CfgBlockKind::Case, self.peek(0).span.start)
                } else {
                    None
                };
                if let (Some(switch_b), Some(case_b)) = (switch_b, case_b) {
                    self.cfg_edge_between(
                        switch_b,
                        case_b,
                        if is_default {
                            CfgEdgeKind::False
                        } else {
                            CfgEdgeKind::True
                        },
                        pos,
                    );
                    self.cfg_set_current(Some(case_b));
                }
                while !self.halted
                    && !self.at_eof()
                    && !self.at_punct("}")
                    && !self.at_ident("case")
                    && !self.at_ident("default")
                {
                    let b = self.pos;
                    self.parse_statement(decl_ctx);
                    if self.pos == b {
                        self.bump();
                    }
                }
                if let (Some(case_end), Some(exit_b)) = (self.cfg_current(), exit_b) {
                    self.cfg_edge_between(
                        case_end,
                        exit_b,
                        CfgEdgeKind::Fallthrough,
                        self.previous_end(),
                    );
                }
            } else {
                self.parse_statement(decl_ctx);
            }
            if self.pos == before {
                self.bump();
            }
        }
        self.eat_punct("}");
        if self.caps.cfg {
            self.cfg_pop_loop();
            self.cfg_set_current(exit_b);
        }
    }

    fn parse_return_statement(&mut self) {
        let kw = self.bump();
        if !self.at_punct(";")
            && !self.at_punct("}")
            && !self.at_eof()
            && !self.peek(0).line_break_before
        {
            let _ = self.parse_expression();
        }
        self.skip_semicolon();
        if self.caps.cfg {
            self.cfg_finish_current(CfgEdgeKind::Return, self.previous_end().max(kw.span.end));
        }
    }

    fn parse_throw_statement(&mut self) {
        let kw = self.bump();
        if !self.peek(0).line_break_before && !self.at_punct(";") && !self.at_eof() {
            let _ = self.parse_expression();
        }
        self.skip_semicolon();
        if self.caps.cfg {
            let pos = self.previous_end().max(kw.span.end);
            let target = self.cfg_exception_target();
            if let Some(cfg) = self.cfg_mut()
                && let Some(current) = cfg.current()
            {
                if let Some(target) = target {
                    cfg.edge_between(current, target, CfgEdgeKind::Throw, pos);
                    cfg.set_current(None);
                } else {
                    cfg.finish_current(CfgEdgeKind::Throw, pos);
                }
            }
        }
    }

    fn parse_break_continue(&mut self, is_break: bool) {
        self.bump();
        if self.peek(0).kind == TokenKind::Ident && !self.peek(0).line_break_before {
            self.bump();
        }
        self.skip_semicolon();
        if self.caps.cfg {
            let target = self.cfg_loop_targets();
            let pos = self.previous_end();
            if let Some(target) = target {
                let to = if is_break {
                    target.break_target
                } else {
                    target.continue_target
                };
                if let Some(cfg) = self.cfg_mut()
                    && let Some(current) = cfg.current()
                {
                    cfg.edge_between(
                        current,
                        to,
                        if is_break {
                            CfgEdgeKind::Break
                        } else {
                            CfgEdgeKind::Continue
                        },
                        pos,
                    );
                    cfg.set_current(None);
                }
            }
        }
    }
}
