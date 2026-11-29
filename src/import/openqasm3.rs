use super::openqasm::{
    MAX_OPENQASM_TOKENS, OpenQasmImportError, OpenQasmImportLimits, OpenQasmResource,
};
use crate::circuit::core::Circuit;
use crate::circuit::operation::GateKind;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Location {
    line: usize,
    column: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TokenKind {
    Identifier(String),
    Number(String),
    StringLiteral(String),
    Semicolon,
    LeftBracket,
    RightBracket,
    Comma,
    LeftParen,
    RightParen,
    Equals,
    Arrow,
    Symbol(char),
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Token {
    kind: TokenKind,
    location: Location,
}

struct Lexer<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    line: usize,
    column: usize,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            chars: source.chars().peekable(),
            line: 1,
            column: 1,
        }
    }

    fn tokenize(mut self) -> Result<Vec<Token>, OpenQasmImportError> {
        let mut tokens = Vec::new();
        while let Some(character) = self.chars.peek().copied() {
            if character.is_whitespace() {
                self.advance();
                continue;
            }
            let location = self.location();
            if character == '/' {
                self.advance();
                match self.chars.peek().copied() {
                    Some('/') => {
                        self.advance();
                        while let Some(next) = self.advance() {
                            if next == '\n' {
                                break;
                            }
                        }
                        continue;
                    }
                    Some('*') => {
                        self.advance();
                        let mut previous = '\0';
                        let mut terminated = false;
                        while let Some(next) = self.advance() {
                            if previous == '*' && next == '/' {
                                terminated = true;
                                break;
                            }
                            previous = next;
                        }
                        if !terminated {
                            return Err(syntax(location, "unterminated block comment"));
                        }
                        continue;
                    }
                    _ => {
                        tokens.push(Token {
                            kind: TokenKind::Symbol('/'),
                            location,
                        });
                        ensure_token_limit(tokens.len(), location)?;
                        continue;
                    }
                }
            }

            let kind = match character {
                ';' => self.single(TokenKind::Semicolon),
                '[' => self.single(TokenKind::LeftBracket),
                ']' => self.single(TokenKind::RightBracket),
                ',' => self.single(TokenKind::Comma),
                '(' => self.single(TokenKind::LeftParen),
                ')' => self.single(TokenKind::RightParen),
                '=' => self.single(TokenKind::Equals),
                '-' => {
                    self.advance();
                    if self.chars.peek().copied() == Some('>') {
                        self.advance();
                        TokenKind::Arrow
                    } else {
                        TokenKind::Symbol('-')
                    }
                }
                '"' | '\'' => self.string_literal(location, character)?,
                value if value.is_ascii_digit() => self.number(),
                value if is_identifier_start(value) => self.identifier(),
                value => {
                    self.advance();
                    TokenKind::Symbol(value)
                }
            };
            tokens.push(Token { kind, location });
            ensure_token_limit(tokens.len(), location)?;
        }
        tokens.push(Token {
            kind: TokenKind::End,
            location: self.location(),
        });
        Ok(tokens)
    }

    fn single(&mut self, kind: TokenKind) -> TokenKind {
        self.advance();
        kind
    }

    fn advance(&mut self) -> Option<char> {
        let character = self.chars.next()?;
        if character == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(character)
    }

    fn location(&self) -> Location {
        Location {
            line: self.line,
            column: self.column,
        }
    }

    fn identifier(&mut self) -> TokenKind {
        let mut value = String::new();
        while self
            .chars
            .peek()
            .copied()
            .is_some_and(is_identifier_continue)
        {
            value.push(self.advance().expect("peeked character must exist"));
        }
        TokenKind::Identifier(value)
    }

    fn number(&mut self) -> TokenKind {
        let mut value = String::new();
        while self
            .chars
            .peek()
            .is_some_and(|character| character.is_ascii_digit() || *character == '.')
        {
            value.push(self.advance().expect("peeked character must exist"));
        }
        TokenKind::Number(value)
    }

    fn string_literal(
        &mut self,
        location: Location,
        delimiter: char,
    ) -> Result<TokenKind, OpenQasmImportError> {
        self.advance();
        let mut value = String::new();
        while let Some(character) = self.advance() {
            if character == delimiter {
                if value.is_empty() {
                    return Err(syntax(location, "string literal must not be empty"));
                }
                return Ok(TokenKind::StringLiteral(value));
            }
            match character {
                '\n' | '\r' | '\t' => {
                    return Err(syntax(location, "unterminated string literal"));
                }
                other => value.push(other),
            }
        }
        Err(syntax(location, "unterminated string literal"))
    }
}

fn is_identifier_start(character: char) -> bool {
    character == '_' || character.is_alphabetic()
}

fn is_identifier_continue(character: char) -> bool {
    is_identifier_start(character) || character.is_alphanumeric()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegisterKind {
    Quantum,
    Classical,
}

#[derive(Clone, Debug)]
struct Register {
    base: usize,
    size: usize,
    is_array: bool,
    kind: RegisterKind,
}

#[derive(Clone, Debug)]
struct Operand {
    name: String,
    index: Option<usize>,
    location: Location,
}

#[derive(Clone, Debug)]
enum ResolvedOperand {
    Scalar(usize),
    Register { base: usize, size: usize },
}

impl ResolvedOperand {
    fn value_at(&self, index: usize) -> usize {
        match self {
            Self::Scalar(value) => *value,
            Self::Register { base, .. } => base + index,
        }
    }

    fn register_size(&self) -> Option<usize> {
        match self {
            Self::Scalar(_) => None,
            Self::Register { size, .. } => Some(*size),
        }
    }
}

#[derive(Debug)]
enum PendingOperation {
    SingleQubit { gate: GateKind, target: usize },
    Cnot { control: usize, target: usize },
    Cz { control: usize, target: usize },
    Mcx { controls: [usize; 2], target: usize },
    Measure { qubit: usize, classical_bit: usize },
}

struct Parser {
    tokens: Vec<Token>,
    position: usize,
    registers: HashMap<String, Register>,
    quantum_count: usize,
    classical_count: usize,
    standard_library_included: bool,
    operations: Vec<PendingOperation>,
    limits: OpenQasmImportLimits,
}

impl Parser {
    fn new(tokens: Vec<Token>, limits: OpenQasmImportLimits) -> Self {
        Self {
            tokens,
            position: 0,
            registers: HashMap::new(),
            quantum_count: 0,
            classical_count: 0,
            standard_library_included: false,
            operations: Vec::new(),
            limits,
        }
    }

    fn parse(mut self) -> Result<Circuit, OpenQasmImportError> {
        self.parse_optional_header()?;
        while !matches!(self.peek().kind, TokenKind::End) {
            self.parse_statement()?;
        }
        if self.quantum_count == 0 {
            return Err(OpenQasmImportError::MissingQuantumRegister);
        }
        let mut circuit = if self.classical_count == 0 {
            Circuit::new(self.quantum_count)
        } else {
            Circuit::with_classical_bits(self.quantum_count, self.classical_count)
        };
        for operation in self.operations {
            match operation {
                PendingOperation::SingleQubit { gate, target } => match gate {
                    GateKind::I => {
                        circuit.i(target);
                    }
                    GateKind::X => {
                        circuit.x(target);
                    }
                    GateKind::Y => {
                        circuit.y(target);
                    }
                    GateKind::Z => {
                        circuit.z(target);
                    }
                    GateKind::H => {
                        circuit.h(target);
                    }
                    GateKind::S => {
                        circuit.s(target);
                    }
                    GateKind::T => {
                        circuit.t(target);
                    }
                    GateKind::Rx(_) | GateKind::Ry(_) | GateKind::Rz(_) | GateKind::U { .. } => {
                        unreachable!("OpenQASM 3 phase one emits only fixed gates")
                    }
                },
                PendingOperation::Cnot { control, target } => {
                    circuit.cnot(control, target);
                }
                PendingOperation::Cz { control, target } => {
                    circuit.cz(control, target);
                }
                PendingOperation::Mcx { controls, target } => {
                    circuit.mcx(&controls, target);
                }
                PendingOperation::Measure {
                    qubit,
                    classical_bit,
                } => {
                    circuit.measure(qubit, classical_bit);
                }
            }
        }
        Ok(circuit)
    }

    fn parse_optional_header(&mut self) -> Result<(), OpenQasmImportError> {
        if !self.peek_identifier("OPENQASM") {
            return Ok(());
        }
        self.advance();
        let (version, location) = self.expect_number("OpenQASM version")?;
        if !valid_version(&version) || version.split('.').next() != Some("3") {
            return Err(OpenQasmImportError::UnsupportedVersion {
                version,
                line: location.line,
                column: location.column,
            });
        }
        self.expect_simple(TokenKind::Semicolon, "`;` after OpenQASM version")
    }

    fn parse_statement(&mut self) -> Result<(), OpenQasmImportError> {
        let token = self.peek().clone();
        let TokenKind::Identifier(keyword) = &token.kind else {
            return Err(syntax(
                token.location,
                format!("expected statement, found {}", describe_token(&token.kind)),
            ));
        };
        match keyword.as_str() {
            "include" => self.parse_include(),
            "qubit" => self.parse_declaration(RegisterKind::Quantum),
            "bit" => self.parse_declaration(RegisterKind::Classical),
            "OPENQASM" => Err(syntax(token.location, "duplicate `OPENQASM` header")),
            "reset" | "barrier" | "if" | "else" | "for" | "while" | "switch" | "let" | "const"
            | "input" | "output" | "gate" | "def" | "extern" | "cal" | "defcal" | "delay"
            | "box" | "qreg" | "creg" | "int" | "uint" | "float" | "angle" | "bool" | "array"
            | "measure" | "ctrl" | "negctrl" | "inv" | "pow" => {
                Err(unsupported(keyword, token.location))
            }
            _ if self.looks_like_assignment() => self.parse_measurement_assignment(),
            _ => self.parse_gate(),
        }
    }

    fn parse_include(&mut self) -> Result<(), OpenQasmImportError> {
        let location = self.advance().location;
        let (path, _) = self.expect_string("include path")?;
        self.expect_simple(TokenKind::Semicolon, "`;` after include")?;
        if path != "stdgates.inc" {
            return Err(OpenQasmImportError::UnsupportedInclude {
                path,
                line: location.line,
                column: location.column,
            });
        }
        if self.standard_library_included {
            return Err(semantic(location, "duplicate `stdgates.inc` include"));
        }
        self.standard_library_included = true;
        Ok(())
    }

    fn parse_declaration(&mut self, kind: RegisterKind) -> Result<(), OpenQasmImportError> {
        let location = self.advance().location;
        let (size, is_array) = if matches!(self.peek().kind, TokenKind::LeftBracket) {
            self.advance();
            let (size, size_location) = self.expect_integer("register size")?;
            if size == 0 {
                return Err(semantic(
                    size_location,
                    "register size must be at least one",
                ));
            }
            self.expect_simple(TokenKind::RightBracket, "`]` after register size")?;
            (size, true)
        } else {
            (1, false)
        };
        let (name, name_location) = self.expect_identifier("register name")?;
        validate_identifier(&name, name_location)?;
        self.expect_simple(TokenKind::Semicolon, "`;` after register declaration")?;
        if self.registers.contains_key(&name) {
            return Err(semantic(
                name_location,
                format!("identifier `{name}` is already declared"),
            ));
        }
        let count = match kind {
            RegisterKind::Quantum => &mut self.quantum_count,
            RegisterKind::Classical => &mut self.classical_count,
        };
        let base = *count;
        *count = count
            .checked_add(size)
            .ok_or_else(|| semantic(location, "total register size overflows this platform"))?;
        if kind == RegisterKind::Quantum {
            if let Some(limit) = self.limits.max_qubits
                && *count > limit
            {
                return Err(resource_limit(
                    OpenQasmResource::Qubits,
                    *count,
                    limit,
                    location,
                ));
            }
            self.check_execution_work(self.operations.len(), location)?;
        }
        self.registers.insert(
            name,
            Register {
                base,
                size,
                is_array,
                kind,
            },
        );
        Ok(())
    }

    fn parse_gate(&mut self) -> Result<(), OpenQasmImportError> {
        let (name, location) = self.expect_identifier("gate name")?;
        if matches!(self.peek().kind, TokenKind::LeftParen) {
            self.advance();
            if matches!(self.peek().kind, TokenKind::RightParen) {
                self.advance();
            } else {
                return Err(OpenQasmImportError::UnsupportedFeature {
                    feature: format!("parameterized gate `{name}`"),
                    line: location.line,
                    column: location.column,
                });
            }
        }
        let arity = supported_gate_arity(&name).ok_or_else(|| {
            if is_standard_gate(&name) {
                OpenQasmImportError::UnsupportedFeature {
                    feature: format!("standard gate `{name}`"),
                    line: location.line,
                    column: location.column,
                }
            } else {
                OpenQasmImportError::UnknownGate {
                    gate: name.clone(),
                    line: location.line,
                    column: location.column,
                }
            }
        })?;
        if !self.standard_library_included {
            return Err(semantic(
                location,
                format!("gate `{name}` requires `include \"stdgates.inc\";`"),
            ));
        }
        let operands = self.parse_operand_list()?;
        self.expect_simple(TokenKind::Semicolon, "`;` after gate call")?;
        if operands.len() != arity {
            return Err(semantic(
                location,
                format!(
                    "gate `{name}` expects {arity} operand(s), found {}",
                    operands.len()
                ),
            ));
        }
        let resolved = operands
            .iter()
            .map(|operand| self.resolve_operand(operand, RegisterKind::Quantum))
            .collect::<Result<Vec<_>, _>>()?;
        let width = broadcast_width(&resolved, location)?;
        self.check_expansion(width, location)?;
        for broadcast_index in 0..width {
            let indices = resolved
                .iter()
                .map(|operand| operand.value_at(broadcast_index))
                .collect::<Vec<_>>();
            for index in 0..indices.len() {
                if indices[..index].contains(&indices[index]) {
                    return Err(semantic(
                        operands[index].location,
                        format!("gate `{name}` uses qubit {} more than once", indices[index]),
                    ));
                }
            }
            self.operations.push(match name.as_str() {
                "id" => PendingOperation::SingleQubit {
                    gate: GateKind::I,
                    target: indices[0],
                },
                "x" => PendingOperation::SingleQubit {
                    gate: GateKind::X,
                    target: indices[0],
                },
                "y" => PendingOperation::SingleQubit {
                    gate: GateKind::Y,
                    target: indices[0],
                },
                "z" => PendingOperation::SingleQubit {
                    gate: GateKind::Z,
                    target: indices[0],
                },
                "h" => PendingOperation::SingleQubit {
                    gate: GateKind::H,
                    target: indices[0],
                },
                "s" => PendingOperation::SingleQubit {
                    gate: GateKind::S,
                    target: indices[0],
                },
                "t" => PendingOperation::SingleQubit {
                    gate: GateKind::T,
                    target: indices[0],
                },
                "cx" | "CX" => PendingOperation::Cnot {
                    control: indices[0],
                    target: indices[1],
                },
                "cz" => PendingOperation::Cz {
                    control: indices[0],
                    target: indices[1],
                },
                "ccx" => PendingOperation::Mcx {
                    controls: [indices[0], indices[1]],
                    target: indices[2],
                },
                _ => unreachable!("gate name and arity were validated"),
            });
        }
        Ok(())
    }

    fn parse_measurement_assignment(&mut self) -> Result<(), OpenQasmImportError> {
        let classical = self.parse_operand()?;
        let location = classical.location;
        self.expect_simple(TokenKind::Equals, "`=` in measurement assignment")?;
        if !self.peek_identifier("measure") {
            let rhs_location = self.peek().location;
            return Err(OpenQasmImportError::UnsupportedFeature {
                feature: "classical assignment".to_string(),
                line: rhs_location.line,
                column: rhs_location.column,
            });
        }
        self.advance();
        let qubit = self.parse_operand()?;
        self.expect_simple(TokenKind::Semicolon, "`;` after measurement")?;
        let classical = self.resolve_operand(&classical, RegisterKind::Classical)?;
        let qubit = self.resolve_operand(&qubit, RegisterKind::Quantum)?;
        let width = match (classical.register_size(), qubit.register_size()) {
            (None, None) => 1,
            (Some(classical_size), Some(qubit_size)) if classical_size == qubit_size => {
                classical_size
            }
            (Some(classical_size), Some(qubit_size)) => {
                return Err(semantic(
                    location,
                    format!(
                        "measurement register sizes differ: {qubit_size} qubits and {classical_size} bits"
                    ),
                ));
            }
            _ => {
                return Err(semantic(
                    location,
                    "measurement operands must both be scalar or both be registers",
                ));
            }
        };
        self.check_expansion(width, location)?;
        for index in 0..width {
            self.operations.push(PendingOperation::Measure {
                qubit: qubit.value_at(index),
                classical_bit: classical.value_at(index),
            });
        }
        Ok(())
    }

    fn parse_operand_list(&mut self) -> Result<Vec<Operand>, OpenQasmImportError> {
        let mut operands = vec![self.parse_operand()?];
        while matches!(self.peek().kind, TokenKind::Comma) {
            self.advance();
            if matches!(self.peek().kind, TokenKind::Semicolon) {
                break;
            }
            operands.push(self.parse_operand()?);
        }
        Ok(operands)
    }

    fn parse_operand(&mut self) -> Result<Operand, OpenQasmImportError> {
        let (name, location) = self.expect_identifier("register operand")?;
        let index = if matches!(self.peek().kind, TokenKind::LeftBracket) {
            self.advance();
            let (index, _) = self.expect_integer("register index")?;
            self.expect_simple(TokenKind::RightBracket, "`]` after register index")?;
            Some(index)
        } else {
            None
        };
        Ok(Operand {
            name,
            index,
            location,
        })
    }

    fn resolve_operand(
        &self,
        operand: &Operand,
        expected_kind: RegisterKind,
    ) -> Result<ResolvedOperand, OpenQasmImportError> {
        let register = self.registers.get(&operand.name).ok_or_else(|| {
            semantic(
                operand.location,
                format!("unknown register `{}`", operand.name),
            )
        })?;
        if register.kind != expected_kind {
            let expected = kind_name(expected_kind);
            let actual = kind_name(register.kind);
            return Err(semantic(
                operand.location,
                format!(
                    "expected a {expected} operand, but `{}` is a {actual} register",
                    operand.name
                ),
            ));
        }
        match operand.index {
            Some(_) if !register.is_array => Err(semantic(
                operand.location,
                format!("scalar `{}` cannot be indexed", operand.name),
            )),
            Some(index) if index >= register.size => Err(semantic(
                operand.location,
                format!(
                    "index {index} is out of range for register `{}` of size {}",
                    operand.name, register.size
                ),
            )),
            Some(index) => Ok(ResolvedOperand::Scalar(register.base + index)),
            None if register.is_array => Ok(ResolvedOperand::Register {
                base: register.base,
                size: register.size,
            }),
            None => Ok(ResolvedOperand::Scalar(register.base)),
        }
    }

    fn check_expansion(
        &self,
        additional: usize,
        location: Location,
    ) -> Result<(), OpenQasmImportError> {
        let expanded = self
            .operations
            .len()
            .checked_add(additional)
            .ok_or_else(|| {
                semantic(location, "expanded operation count overflows this platform")
            })?;
        if expanded > self.limits.max_operations {
            return Err(resource_limit(
                OpenQasmResource::Operations,
                expanded,
                self.limits.max_operations,
                location,
            ));
        }
        self.check_execution_work(expanded, location)?;
        Ok(())
    }

    fn check_execution_work(
        &self,
        operation_count: usize,
        location: Location,
    ) -> Result<(), OpenQasmImportError> {
        let Some(limit) = self.limits.max_execution_work else {
            return Ok(());
        };
        let requested = 1usize
            .checked_shl(self.quantum_count as u32)
            .and_then(|state_size| operation_count.checked_mul(state_size))
            .unwrap_or(usize::MAX);
        if requested > limit {
            return Err(resource_limit(
                OpenQasmResource::ExecutionWork,
                requested,
                limit,
                location,
            ));
        }
        Ok(())
    }

    fn looks_like_assignment(&self) -> bool {
        let mut index = self.position + 1;
        if matches!(
            self.tokens.get(index).map(|token| &token.kind),
            Some(TokenKind::LeftBracket)
        ) {
            index += 1;
            if !matches!(
                self.tokens.get(index).map(|token| &token.kind),
                Some(TokenKind::Number(_))
            ) {
                return false;
            }
            index += 1;
            if !matches!(
                self.tokens.get(index).map(|token| &token.kind),
                Some(TokenKind::RightBracket)
            ) {
                return false;
            }
            index += 1;
        }
        matches!(
            self.tokens.get(index).map(|token| &token.kind),
            Some(TokenKind::Equals)
        )
    }

    fn peek_identifier(&self, expected: &str) -> bool {
        matches!(&self.peek().kind, TokenKind::Identifier(value) if value == expected)
    }

    fn expect_identifier(
        &mut self,
        expected: &str,
    ) -> Result<(String, Location), OpenQasmImportError> {
        let token = self.advance().clone();
        match token.kind {
            TokenKind::Identifier(value) => Ok((value, token.location)),
            other => Err(syntax(
                token.location,
                format!("expected {expected}, found {}", describe_token(&other)),
            )),
        }
    }

    fn expect_number(&mut self, expected: &str) -> Result<(String, Location), OpenQasmImportError> {
        let token = self.advance().clone();
        match token.kind {
            TokenKind::Number(value) => Ok((value, token.location)),
            other => Err(syntax(
                token.location,
                format!("expected {expected}, found {}", describe_token(&other)),
            )),
        }
    }

    fn expect_integer(&mut self, expected: &str) -> Result<(usize, Location), OpenQasmImportError> {
        let (number, location) = self.expect_number(expected)?;
        if number.contains('.') {
            return Err(syntax(location, format!("{expected} must be an integer")));
        }
        let value = number
            .parse()
            .map_err(|_| syntax(location, format!("{expected} is too large")))?;
        Ok((value, location))
    }

    fn expect_string(&mut self, expected: &str) -> Result<(String, Location), OpenQasmImportError> {
        let token = self.advance().clone();
        match token.kind {
            TokenKind::StringLiteral(value) => Ok((value, token.location)),
            other => Err(syntax(
                token.location,
                format!("expected {expected}, found {}", describe_token(&other)),
            )),
        }
    }

    fn expect_simple(
        &mut self,
        expected_kind: TokenKind,
        expected: &str,
    ) -> Result<(), OpenQasmImportError> {
        let token = self.advance().clone();
        if token.kind == expected_kind {
            Ok(())
        } else {
            Err(syntax(
                token.location,
                format!("expected {expected}, found {}", describe_token(&token.kind)),
            ))
        }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.position]
    }

    fn advance(&mut self) -> &Token {
        let token = &self.tokens[self.position];
        if !matches!(token.kind, TokenKind::End) {
            self.position += 1;
        }
        token
    }
}

pub(super) fn parse_openqasm3(
    source: &str,
    limits: OpenQasmImportLimits,
) -> Result<Circuit, OpenQasmImportError> {
    let tokens = Lexer::new(source).tokenize()?;
    Parser::new(tokens, limits).parse()
}

fn valid_version(version: &str) -> bool {
    let mut parts = version.split('.');
    let Some(major) = parts.next() else {
        return false;
    };
    let minor = parts.next();
    parts.next().is_none()
        && !major.is_empty()
        && major.chars().all(|character| character.is_ascii_digit())
        && minor.is_none_or(|minor| {
            !minor.is_empty() && minor.chars().all(|character| character.is_ascii_digit())
        })
}

fn validate_identifier(name: &str, location: Location) -> Result<(), OpenQasmImportError> {
    if is_reserved(name) {
        return Err(syntax(
            location,
            format!("reserved word `{name}` cannot be used as a register name"),
        ));
    }
    Ok(())
}

fn is_reserved(name: &str) -> bool {
    matches!(
        name,
        "OPENQASM"
            | "include"
            | "qubit"
            | "bit"
            | "measure"
            | "reset"
            | "barrier"
            | "if"
            | "else"
            | "for"
            | "in"
            | "while"
            | "switch"
            | "case"
            | "default"
            | "break"
            | "continue"
            | "end"
            | "return"
            | "let"
            | "const"
            | "gate"
            | "def"
            | "extern"
            | "cal"
            | "defcal"
            | "defcalgrammar"
            | "box"
            | "delay"
            | "nop"
            | "input"
            | "output"
            | "readonly"
            | "mutable"
            | "qreg"
            | "creg"
            | "int"
            | "uint"
            | "float"
            | "angle"
            | "bool"
            | "complex"
            | "array"
            | "void"
            | "duration"
            | "stretch"
            | "gphase"
            | "inv"
            | "pow"
            | "ctrl"
            | "negctrl"
            | "durationof"
            | "pragma"
            | "im"
            | "true"
            | "false"
    )
}

fn supported_gate_arity(name: &str) -> Option<usize> {
    match name {
        "id" | "x" | "y" | "z" | "h" | "s" | "t" => Some(1),
        "cx" | "CX" | "cz" => Some(2),
        "ccx" => Some(3),
        _ => None,
    }
}

fn is_standard_gate(name: &str) -> bool {
    matches!(
        name,
        "p" | "x"
            | "y"
            | "z"
            | "h"
            | "s"
            | "sdg"
            | "t"
            | "tdg"
            | "sx"
            | "rx"
            | "ry"
            | "rz"
            | "cx"
            | "cy"
            | "cz"
            | "cp"
            | "crx"
            | "cry"
            | "crz"
            | "ch"
            | "swap"
            | "ccx"
            | "cswap"
            | "CX"
            | "phase"
            | "cphase"
            | "id"
            | "u1"
            | "u2"
            | "u3"
            | "U"
    )
}

fn broadcast_width(
    operands: &[ResolvedOperand],
    location: Location,
) -> Result<usize, OpenQasmImportError> {
    let mut width = None;
    for operand in operands {
        if let Some(size) = operand.register_size() {
            if width.is_some_and(|expected| expected != size) {
                return Err(semantic(
                    location,
                    "broadcast register operands must have equal lengths",
                ));
            }
            width = Some(size);
        }
    }
    Ok(width.unwrap_or(1))
}

fn kind_name(kind: RegisterKind) -> &'static str {
    match kind {
        RegisterKind::Quantum => "quantum",
        RegisterKind::Classical => "classical",
    }
}

fn describe_token(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Identifier(value) | TokenKind::Number(value) => format!("`{value}`"),
        TokenKind::StringLiteral(value) => format!("\"{value}\""),
        TokenKind::Semicolon => "`;`".to_string(),
        TokenKind::LeftBracket => "`[`".to_string(),
        TokenKind::RightBracket => "`]`".to_string(),
        TokenKind::Comma => "`,`".to_string(),
        TokenKind::LeftParen => "`(`".to_string(),
        TokenKind::RightParen => "`)`".to_string(),
        TokenKind::Equals => "`=`".to_string(),
        TokenKind::Arrow => "`->`".to_string(),
        TokenKind::Symbol(character) => format!("`{character}`"),
        TokenKind::End => "end of input".to_string(),
    }
}

fn unsupported(feature: &str, location: Location) -> OpenQasmImportError {
    OpenQasmImportError::UnsupportedFeature {
        feature: feature.to_string(),
        line: location.line,
        column: location.column,
    }
}

fn syntax(location: Location, message: impl Into<String>) -> OpenQasmImportError {
    OpenQasmImportError::Syntax {
        line: location.line,
        column: location.column,
        message: message.into(),
    }
}

fn semantic(location: Location, message: impl Into<String>) -> OpenQasmImportError {
    OpenQasmImportError::Semantic {
        line: location.line,
        column: location.column,
        message: message.into(),
    }
}

fn resource_limit(
    resource: OpenQasmResource,
    requested: usize,
    limit: usize,
    location: Location,
) -> OpenQasmImportError {
    OpenQasmImportError::ResourceLimit {
        resource,
        requested,
        limit,
        line: location.line,
        column: location.column,
    }
}

fn ensure_token_limit(count: usize, location: Location) -> Result<(), OpenQasmImportError> {
    if count > MAX_OPENQASM_TOKENS {
        return Err(resource_limit(
            OpenQasmResource::Tokens,
            count,
            MAX_OPENQASM_TOKENS,
            location,
        ));
    }
    Ok(())
}
