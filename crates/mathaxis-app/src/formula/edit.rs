//! Cursor, selección y teclas de una fórmula.

use super::tree::{
    is_function, is_range, is_separator, joined, names, run_start, seq_at, seq_at_mut, split_words,
    symbol, to_text, words, Cursor, Delim, Entry, Node, Seq,
};
use mathaxis_core::lexer::is_letter;

/// Tecla de edición, ya separada de egui.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
}

/// Fórmula en edición.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Editor {
    pub root: Seq,
    pub cursor: Cursor,
    /// Otro extremo de la selección.
    pub anchor: Option<Cursor>,
    /// Se acaba de cerrar una fila de matriz: la coma abre la siguiente.
    row_done: bool,
}

impl Editor {
    pub fn new(root: Seq) -> Editor {
        let cursor = Cursor {
            path: Vec::new(),
            pos: root.len(),
        };
        Editor {
            root,
            cursor,
            anchor: None,
            row_done: false,
        }
    }

    pub fn text(&self) -> String {
        to_text(&self.root)
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_empty()
    }

    fn seq(&self) -> &Seq {
        seq_at(&self.root, &self.cursor.path)
    }

    fn seq_mut(&mut self) -> &mut Seq {
        seq_at_mut(&mut self.root, &self.cursor.path)
    }

    /// Nodo que contiene el hueco actual.
    fn parent(&self) -> Option<&Node> {
        let (&(i, _), up) = self.cursor.path.split_last()?;
        Some(&seq_at(&self.root, up)[i])
    }

    fn prev(&self) -> Option<&Node> {
        self.cursor.pos.checked_sub(1).map(|i| &self.seq()[i])
    }

    fn enter(&mut self, node: usize, child: usize, end: bool) {
        self.cursor.path.push((node, child));
        self.cursor.pos = if end { self.seq().len() } else { 0 };
    }

    /// Sale del hueco y queda antes o después del nodo.
    fn leave(&mut self, after: bool) -> bool {
        let Some((i, _)) = self.cursor.path.pop() else {
            return false;
        };
        self.cursor.pos = i + usize::from(after);
        if after {
            self.settle(i);
        }
        true
    }

    /// Al salir de una lista `[1, 2]` se convierte en vector columna.
    fn settle(&mut self, i: usize) {
        match &mut self.seq_mut()[i] {
            Node::Matrix { cols, entry, .. } => {
                if *entry == Entry::List {
                    *cols = 1;
                }
                *entry = Entry::Done;
            }
            Node::Group { closed, .. } => *closed = true,
            _ => {}
        }
    }

    // ------------------------------------------------------------ selección

    /// Hueco común y nodos seleccionados.
    pub fn selection(&self) -> Option<(Vec<(usize, usize)>, std::ops::Range<usize>)> {
        let (a, b) = (self.anchor.as_ref()?, &self.cursor);
        let n = a
            .path
            .iter()
            .zip(&b.path)
            .take_while(|(x, y)| x == y)
            .count();
        // Posición de cada extremo en el hueco común, en medias unidades.
        let place = |c: &Cursor| match c.path.get(n) {
            Some((i, _)) => (*i, *i + 1),
            None => (c.pos, c.pos),
        };
        let (pa, pb) = (place(a), place(b));
        let r = pa.0.min(pb.0)..pa.1.max(pb.1);
        (!r.is_empty()).then(|| (a.path[..n].to_vec(), r))
    }

    pub fn selected_text(&self) -> Option<String> {
        let (path, r) = self.selection()?;
        Some(to_text(&seq_at(&self.root, &path)[r].to_vec()))
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Cursor::default());
        self.cursor = Cursor {
            path: Vec::new(),
            pos: self.root.len(),
        };
    }

    /// Extrae la selección y deja el cursor en su lugar.
    fn take_selection(&mut self) -> Option<Seq> {
        let (path, r) = self.selection()?;
        self.anchor = None;
        self.cursor = Cursor { path, pos: r.start };
        Some(self.seq_mut().drain(r).collect())
    }

    pub fn cut(&mut self) -> Option<String> {
        let s = self.selected_text()?;
        self.take_selection();
        Some(s)
    }

    /// Sitúa el cursor; con `extend` amplía la selección.
    pub fn place(&mut self, c: Cursor, extend: bool) {
        if extend {
            self.anchor.get_or_insert_with(|| self.cursor.clone());
        } else {
            self.anchor = None;
        }
        self.row_done = false;
        self.cursor = c;
    }

    // ----------------------------------------------------------- movimiento

    fn step_left(&mut self) -> bool {
        if self.cursor.pos > 0 {
            let i = self.cursor.pos - 1;
            let n = self.seq()[i].children();
            if n > 0 {
                self.enter(i, n - 1, true);
            } else {
                self.cursor.pos = i;
            }
            return true;
        }
        match self.cursor.path.last().copied() {
            Some((i, k)) if k > 0 => {
                self.cursor.path.pop();
                self.enter(i, k - 1, true);
                true
            }
            _ => self.leave(false),
        }
    }

    fn step_right(&mut self) -> bool {
        let (pos, len) = (self.cursor.pos, self.seq().len());
        if pos < len {
            if self.seq()[pos].children() > 0 {
                self.enter(pos, 0, false);
            } else {
                self.cursor.pos += 1;
            }
            return true;
        }
        let kids = self.parent().map_or(0, Node::children);
        match self.cursor.path.last().copied() {
            Some((i, k)) if k + 1 < kids => {
                self.cursor.path.pop();
                self.enter(i, k + 1, false);
                true
            }
            _ => self.leave(true),
        }
    }

    // --------------------------------------------------------------- teclas

    /// Aplica una tecla. Devuelve si ha hecho algo.
    pub fn key(&mut self, k: Key, extend: bool) -> bool {
        match k {
            Key::Char(c) => {
                self.insert(c);
                true
            }
            Key::Backspace => self.backspace(),
            Key::Delete => self.delete(),
            Key::Left | Key::Right => {
                self.row_done = false;
                if !extend {
                    if let Some((path, r)) = self.selection() {
                        let pos = if k == Key::Left { r.start } else { r.end };
                        self.cursor = Cursor { path, pos };
                        self.anchor = None;
                        return true;
                    }
                    self.anchor = None;
                } else {
                    self.anchor.get_or_insert_with(|| self.cursor.clone());
                }
                if k == Key::Left {
                    self.step_left()
                } else {
                    self.step_right()
                }
            }
            Key::Home | Key::End => {
                self.row_done = false;
                if extend {
                    self.anchor.get_or_insert_with(|| self.cursor.clone());
                } else {
                    self.anchor = None;
                }
                let at = |e: &Self| if k == Key::Home { 0 } else { e.seq().len() };
                // La segunda pulsación va al principio o al final de la fila.
                if self.cursor.pos == at(self) {
                    self.cursor.path.clear();
                }
                self.cursor.pos = at(self);
                true
            }
        }
    }

    /// Teclea un texto carácter a carácter.
    pub fn type_text(&mut self, s: &str) {
        for c in s.chars() {
            // Los teclados con tecla muerta entregan `^` y la vocal juntas.
            let dead = match c {
                'â' => Some('a'),
                'ê' => Some('e'),
                'î' => Some('i'),
                'ô' => Some('o'),
                'û' => Some('u'),
                _ => None,
            };
            match dead {
                Some(v) => {
                    self.insert('^');
                    self.insert(v);
                }
                None => self.insert(c),
            }
        }
    }

    /// Inserta una fórmula ya formada, como al pegar.
    pub fn insert_seq(&mut self, s: Seq) {
        self.take_selection();
        let (at, n) = (self.cursor.pos, s.len());
        self.seq_mut().splice(at..at, s);
        self.cursor.pos = at + n;
        self.row_done = false;
    }

    fn put(&mut self, n: Node) {
        let at = self.cursor.pos;
        self.seq_mut().insert(at, n);
        self.cursor.pos += 1;
    }

    fn insert(&mut self, c: char) {
        if self.row_done {
            match c {
                ',' | ';' | ' ' => return,
                '[' => {
                    self.row_done = false;
                    return self.matrix_row();
                }
                ']' => {
                    self.row_done = false;
                    self.leave(true);
                    return;
                }
                _ => self.row_done = false,
            }
        }
        match c {
            '(' | '{' => {
                let delim = if c == '(' { Delim::Paren } else { Delim::Brace };
                self.open(delim);
            }
            '|' => {
                // Dentro de unas barras abiertas, las cierra.
                let inside = self.enclosing(Delim::Bar);
                match inside {
                    Some(n) => self.close(n),
                    None => self.open(Delim::Bar),
                }
            }
            ')' | '}' => {
                let d = if c == ')' { Delim::Paren } else { Delim::Brace };
                if let Some(n) = self.enclosing(d) {
                    self.close(n);
                }
            }
            '[' => self.open_matrix(),
            ']' => match self.enclosing(Delim::Bracket) {
                Some(n) if self.matrix_depth() < Some(n) => self.close(n),
                _ => self.close_matrix(),
            },
            '/' | '÷' => self.fraction(),
            '^' => self.script(true),
            '_' => self.script(false),
            '²' | '³' => {
                self.script(true);
                self.put(Node::Char(if c == '²' { '2' } else { '3' }));
                self.leave(true);
            }
            '√' => {
                let body = self.take_selection().unwrap_or_default();
                self.put(Node::Sqrt(body));
                let i = self.cursor.pos - 1;
                self.enter(i, 0, true);
            }
            ' ' => self.space(),
            c if c.is_control() => {}
            c => self.symbol(c),
        }
    }

    /// Niveles que hay que subir hasta el grupo indicado.
    fn enclosing(&self, d: Delim) -> Option<usize> {
        let p = &self.cursor.path;
        (0..p.len()).rev().find(|&k| {
            matches!(&seq_at(&self.root, &p[..k])[p[k].0], Node::Group { delim, .. } if *delim == d)
        })
    }

    fn open(&mut self, delim: Delim) {
        if let Some(body) = self.take_selection() {
            self.put(Node::group(delim, body));
            return;
        }
        // Sin cierre todavía: abarca lo que hay a la derecha.
        let at = self.cursor.pos;
        let body = self.seq_mut().split_off(at);
        self.put(Node::Group {
            delim,
            body,
            closed: false,
        });
        self.enter(at, 0, false);
    }

    /// Cierra el grupo del nivel `k`; lo que quede a la derecha sale de él.
    fn close(&mut self, k: usize) {
        self.anchor = None;
        // Desde un exponente se cierra el paréntesis que lo contiene.
        while self.cursor.path.len() > k + 1 {
            self.leave(true);
        }
        let at = self.cursor.pos;
        let open = matches!(self.parent(), Some(Node::Group { closed: false, .. }));
        let rest = if open {
            self.seq_mut().split_off(at)
        } else {
            Vec::new()
        };
        self.leave(true);
        let at = self.cursor.pos;
        self.seq_mut().splice(at..at, rest);
    }

    fn fraction(&mut self) {
        if let Some(num) = self.take_selection() {
            self.put(Node::Frac(num, Vec::new()));
        } else {
            let end = self.cursor.pos;
            let s = self.seq();
            let mut a = end;
            while a > 0 && !is_separator(s, a - 1) {
                a -= 1;
            }
            let mut num: Seq = self.seq_mut().drain(a..end).collect();
            // Los paréntesis que solo agrupan el numerador sobran.
            if let [Node::Group {
                delim: Delim::Paren,
                body,
                ..
            }] = num.as_mut_slice()
            {
                if !body.contains(&Node::Char(',')) {
                    num = std::mem::take(body);
                }
            }
            self.cursor.pos = a;
            self.put(Node::Frac(num, Vec::new()));
        }
        let i = self.cursor.pos - 1;
        let empty = self.seq()[i].child(0).is_empty();
        self.enter(i, usize::from(!empty), true);
    }

    fn script(&mut self, sup: bool) {
        // `x_1^2`: el exponente es de `x`, no del subíndice.
        if sup && matches!(self.in_script(), Some(Node::Sub(_))) {
            self.leave(true);
        }
        if self.selection().is_some() {
            // Se eleva lo seleccionado, entre paréntesis si es más de un signo.
            let s = self.take_selection().unwrap_or_default();
            if s.len() == 1 {
                self.insert_seq(s);
            } else {
                self.put(Node::group(Delim::Paren, s));
            }
        }
        let same = |n: Option<&Node>| match n {
            Some(Node::Sup(_)) => sup,
            Some(Node::Sub(_)) => !sup,
            _ => false,
        };
        let pos = self.cursor.pos;
        if same(self.seq().get(pos)) {
            return self.enter(pos, 0, true);
        }
        if pos > 0 && same(self.prev()) {
            return self.enter(pos - 1, 0, true);
        }
        self.put(if sup {
            Node::Sup(Vec::new())
        } else {
            Node::Sub(Vec::new())
        });
        self.enter(pos, 0, true);
    }

    fn in_script(&self) -> Option<&Node> {
        self.parent()
            .filter(|n| matches!(n, Node::Sup(_) | Node::Sub(_)))
    }

    /// El cursor está al final de un exponente o subíndice con contenido.
    fn at_script_end(&self) -> bool {
        let s = self.seq();
        // Un signo suelto todavía espera su número.
        let ready = !matches!(s.as_slice(), [] | [Node::Char('−' | '+')]);
        self.in_script().is_some() && ready && self.cursor.pos == s.len()
    }

    fn space(&mut self) {
        self.take_selection();
        if self.at_script_end() {
            self.leave(true);
            return;
        }
        self.unbox();
        // Solo cuenta entre letras: `a tan` no es `atan`.
        if self.prev().and_then(Node::char).is_some_and(is_letter) {
            self.put(Node::Char(' '));
        }
    }

    fn symbol(&mut self, c: char) {
        self.take_selection();
        let c = match c {
            '-' | '–' => '−',
            '*' | '×' | '⋅' => '·',
            '\'' | '’' => '′',
            '↦' => '→',
            'ϕ' => 'φ',
            c => c,
        };
        let ends = matches!(
            c,
            '+' | '−' | '=' | '~' | '<' | '>' | '≤' | '≥' | '≠' | ',' | ';' | ':' | '→'
        );
        while ends && self.at_script_end() {
            self.leave(true);
        }
        // Un subíndice solo tiene letras y cifras.
        if matches!(self.in_script(), Some(Node::Sub(_))) && !c.is_alphanumeric() {
            self.leave(true);
        }
        if matches!(c, ',' | ';') {
            self.unbox();
            if self.rebox() || matches!(self.parent(), Some(Node::Matrix { .. })) {
                return if c == ',' {
                    self.matrix_column()
                } else {
                    self.matrix_row()
                };
            }
        }
        // Signos compuestos.
        let joined = match (self.prev().and_then(Node::char), c) {
            (Some('<'), '=') => Some('≤'),
            (Some('>'), '=') => Some('≥'),
            (Some('!'), '=') => Some('≠'),
            (Some('−'), '>') => Some('→'),
            _ => None,
        };
        if let Some(j) = joined {
            let i = self.cursor.pos - 1;
            self.seq_mut()[i] = Node::Char(j);
            return;
        }
        // Espacio que ya no separa dos letras.
        if self.prev() == Some(&Node::Char(' ')) && !is_letter(c) {
            let i = self.cursor.pos - 1;
            self.seq_mut().remove(i);
            self.cursor.pos = i;
        }
        self.finish_gamma(c);
        self.put(Node::Char(c));
        if c == '.' {
            self.unbox();
        }
        if is_letter(c) && !matches!(self.in_script(), Some(Node::Sub(_))) {
            self.complete_word();
        }
    }

    /// `gamma` pasa a ser la letra si no le siguen argumentos.
    fn finish_gamma(&mut self, next: char) {
        let end = self.cursor.pos;
        if end < 5 || is_letter(next) {
            return;
        }
        let word: String = self.seq()[end - 5..end]
            .iter()
            .filter_map(Node::char)
            .collect();
        if word == "gamma" {
            self.seq_mut().drain(end - 5..end);
            self.cursor.pos = end - 5;
            self.put(Node::Char('γ'));
        }
    }

    /// Convierte la palabra recién terminada en su símbolo o estructura.
    fn complete_word(&mut self) {
        let end = self.cursor.pos;
        let a = run_start(self.seq(), end);
        let run: Vec<char> = self.seq()[a..end].iter().filter_map(Node::char).collect();
        let parts = split_words(&run);
        let Some(&(i, j)) = parts.last() else { return };
        // Puede ser el principio de una palabra más larga: `epsi` + `lon`.
        let longer = parts.iter().any(|&(p, _)| {
            let rest: String = run[p..].iter().collect();
            p <= i
                && words()
                    .iter()
                    .any(|w| w.len() > rest.len() && w.starts_with(&rest))
        });
        if longer {
            return;
        }
        let w: String = run[i..j].iter().collect();
        let start = a + i;
        let replace = |e: &mut Self, n: Node| {
            e.seq_mut().drain(start..end);
            e.cursor.pos = start;
            e.put(n);
        };
        match w.as_str() {
            "sqrt" => {
                replace(self, Node::Sqrt(Vec::new()));
                self.enter(start, 0, true);
            }
            "nthroot" => {
                replace(self, Node::Root(Vec::new(), Vec::new()));
                self.enter(start, 0, true);
            }
            "cbrt" => {
                replace(self, Node::Root(vec![Node::Char('3')], Vec::new()));
                self.enter(start, 1, true);
            }
            w => {
                if let Some(c) = symbol(w) {
                    replace(self, Node::Char(c));
                }
            }
        }
    }

    // --------------------------------------------------------------- borrado

    fn backspace(&mut self) -> bool {
        self.row_done = false;
        if self.take_selection().is_some() {
            return true;
        }
        self.anchor = None;
        if self.cursor.pos > 0 {
            let i = self.cursor.pos - 1;
            let n = &self.seq()[i];
            let blank = (0..n.children()).all(|k| n.child(k).is_empty());
            if blank {
                self.seq_mut().remove(i);
                self.cursor.pos = i;
                return true;
            }
            let last = n.children() - 1;
            if let Node::Group { closed, .. } = &mut self.seq_mut()[i] {
                // Se borra el cierre: el grupo queda abierto.
                *closed = false;
            }
            self.enter(i, last, true);
            return true;
        }
        let Some((i, k)) = self.cursor.path.last().copied() else {
            return false;
        };
        if matches!(self.parent(), Some(Node::Matrix { .. })) {
            return self.matrix_backspace();
        }
        if let (Some(Node::Root(..)), 1) = (self.parent(), k) {
            self.cursor.path.pop();
            self.enter(i, 0, true);
            return true;
        }
        // Al principio de un hueco se deshace la estructura.
        self.cursor.path.pop();
        let n = self.seq_mut().remove(i);
        let mut flat = Vec::new();
        let mut at = i;
        for c in 0..n.children() {
            if c == k {
                at = i + flat.len();
            }
            flat.extend(n.child(c).iter().cloned());
        }
        self.seq_mut().splice(i..i, flat);
        self.cursor.pos = at;
        true
    }

    fn delete(&mut self) -> bool {
        self.row_done = false;
        if self.take_selection().is_some() {
            return true;
        }
        let pos = self.cursor.pos;
        match self.seq().get(pos) {
            Some(n) if (0..n.children()).all(|k| n.child(k).is_empty()) => {
                self.seq_mut().remove(pos);
                true
            }
            Some(_) => {
                self.enter(pos, 0, false);
                true
            }
            None => false,
        }
    }

    // --------------------------------------------------------------- matrices

    /// Nivel de la matriz en la que está el cursor.
    fn matrix_depth(&self) -> Option<usize> {
        let p = &self.cursor.path;
        (0..p.len())
            .rev()
            .find(|&k| matches!(seq_at(&self.root, &p[..k])[p[k].0], Node::Matrix { .. }))
    }

    /// La lista de una fila en la que se escribe es un rango o una comprensión:
    /// deja de ser una matriz.
    fn unbox(&mut self) {
        let range = is_range(self.seq());
        let list = matches!(
            self.parent(),
            Some(Node::Matrix { cells, cols, entry: Entry::List }) if cells.len() == *cols
        );
        if !range || !list {
            return;
        }
        let Some((i, k)) = self.cursor.path.pop() else {
            return;
        };
        let pos = self.cursor.pos;
        let apart = names(&self.seq()[..i]);
        let Node::Matrix { cells, .. } = self.seq_mut().remove(i) else {
            return;
        };
        let before: usize = cells[..k].iter().map(|c| c.len() + 1).sum();
        // Con un espacio delante era un producto y no un índice.
        let i = if i > 0 && self.seq()[i - 1] == Node::Char(' ') {
            self.seq_mut()[i - 1] = Node::Char('·');
            i
        } else if apart {
            self.seq_mut().insert(i, Node::Char('·'));
            i + 1
        } else {
            i
        };
        self.seq_mut().insert(
            i,
            Node::Group {
                delim: Delim::Bracket,
                body: joined(cells),
                closed: false,
            },
        );
        self.cursor.path.push((i, 0));
        self.cursor.pos = before + pos;
    }

    /// `A[1, 2]`: con más de una celda es una matriz y no un índice.
    fn rebox(&mut self) -> bool {
        let index = matches!(
            self.parent(),
            Some(Node::Group { delim: Delim::Bracket, body, .. }) if !is_range(body)
        );
        let Some(&(i, _)) = self.cursor.path.last().filter(|_| index) else {
            return false;
        };
        let up = self.cursor.path[..self.cursor.path.len() - 1].to_vec();
        let n = &mut seq_at_mut(&mut self.root, &up)[i];
        let body = std::mem::take(n.child_mut(0));
        *n = Node::Matrix {
            cells: vec![body],
            cols: 1,
            entry: Entry::List,
        };
        true
    }

    fn open_matrix(&mut self) {
        // `L_1[3]`: el índice es de la lista, no del subíndice.
        if matches!(self.in_script(), Some(Node::Sub(_))) && self.at_script_end() {
            self.leave(true);
        }
        // `[[` dentro de una lista vacía: se escriben las filas una a una.
        if self.seq().is_empty() {
            if let Some((&(i, _), up)) = self.cursor.path.split_last() {
                if let Node::Matrix { entry, cells, .. } = &mut seq_at_mut(&mut self.root, up)[i] {
                    if *entry == Entry::List && cells.len() == 1 {
                        *entry = Entry::Rows;
                        return;
                    }
                }
            }
        }
        if self.selection().is_none() && names(&self.seq()[..self.cursor.pos]) {
            return self.open(Delim::Bracket);
        }
        let body = self.take_selection().unwrap_or_default();
        self.put(Node::Matrix {
            cells: vec![body],
            cols: 1,
            entry: Entry::List,
        });
        let i = self.cursor.pos - 1;
        self.enter(i, 0, true);
    }

    fn close_matrix(&mut self) {
        let p = &self.cursor.path;
        let Some(k) = (0..p.len())
            .rev()
            .find(|&k| matches!(seq_at(&self.root, &p[..k])[p[k].0], Node::Matrix { .. }))
        else {
            return;
        };
        self.anchor = None;
        while self.cursor.path.len() > k + 1 {
            self.leave(true);
        }
        let rows = matches!(
            self.parent(),
            Some(Node::Matrix {
                entry: Entry::Rows,
                ..
            })
        );
        if rows {
            // El primer `]` cierra la fila y el segundo, la matriz.
            self.row_done = true;
        } else {
            self.leave(true);
        }
    }

    /// Filas y columnas de la matriz en la que está el cursor.
    pub fn matrix(&self) -> Option<(usize, usize)> {
        let p = &self.cursor.path;
        (0..p.len())
            .rev()
            .find_map(|k| match &seq_at(&self.root, &p[..k])[p[k].0] {
                Node::Matrix { cells, cols, .. } => Some((cells.len() / cols, *cols)),
                _ => None,
            })
    }

    /// Sube hasta la celda y la edita: `f(celdas, columnas, índice)` devuelve la
    /// celda en la que queda el cursor.
    fn with_matrix(&mut self, f: impl FnOnce(&mut Vec<Seq>, &mut usize, usize) -> usize) -> bool {
        let p = &self.cursor.path;
        let Some(k) = (0..p.len())
            .rev()
            .find(|&k| matches!(seq_at(&self.root, &p[..k])[p[k].0], Node::Matrix { .. }))
        else {
            return false;
        };
        self.cursor.path.truncate(k + 1);
        self.anchor = None;
        let (i, cell) = self.cursor.path[k];
        let up = self.cursor.path[..k].to_vec();
        let Node::Matrix { cells, cols, .. } = &mut seq_at_mut(&mut self.root, &up)[i] else {
            return false;
        };
        let to = f(cells, cols, cell);
        self.cursor.path[k].1 = to;
        self.cursor.pos = self.seq().len();
        true
    }

    /// Coma: siguiente celda de la fila, o una columna nueva.
    fn matrix_column(&mut self) {
        self.with_matrix(|cells, cols, i| {
            let (r, c) = (i / *cols, i % *cols);
            if c + 1 < *cols {
                return i + 1;
            }
            insert_column(cells, *cols, c + 1);
            *cols += 1;
            r * *cols + c + 1
        });
    }

    /// Punto y coma: fila nueva debajo.
    fn matrix_row(&mut self) {
        self.explicit();
        self.with_matrix(|cells, cols, i| {
            let at = (i / *cols + 1) * *cols;
            cells.splice(at..at, vec![Vec::new(); *cols]);
            at
        });
    }

    fn explicit(&mut self) {
        let p = self.cursor.path.clone();
        for k in (0..p.len()).rev() {
            if let Node::Matrix { entry, .. } = &mut seq_at_mut(&mut self.root, &p[..k])[p[k].0] {
                if *entry == Entry::List {
                    *entry = Entry::Done;
                }
                return;
            }
        }
    }

    pub fn add_row(&mut self) {
        self.matrix_row();
    }

    pub fn add_column(&mut self) {
        self.explicit();
        self.with_matrix(|cells, cols, i| {
            let (r, c) = (i / *cols, i % *cols);
            insert_column(cells, *cols, c + 1);
            *cols += 1;
            r * *cols + c + 1
        });
    }

    pub fn remove_row(&mut self) {
        self.explicit();
        self.with_matrix(|cells, cols, i| {
            if cells.len() > *cols {
                let r = i / *cols;
                cells.drain(r * *cols..(r + 1) * *cols);
            }
            i.min(cells.len() - 1)
        });
    }

    pub fn remove_column(&mut self) {
        self.explicit();
        self.with_matrix(|cells, cols, i| {
            let (r, c) = (i / *cols, i % *cols);
            if *cols == 1 {
                return i;
            }
            for k in (0..cells.len() / *cols).rev() {
                cells.remove(k * *cols + c);
            }
            *cols -= 1;
            r * *cols + c.min(*cols - 1)
        });
    }

    fn matrix_backspace(&mut self) -> bool {
        let Some(&(i, k)) = self.cursor.path.last() else {
            return false;
        };
        let Some(Node::Matrix { cells, cols, .. }) = self.parent() else {
            return false;
        };
        let cols = *cols;
        if cells.iter().all(Vec::is_empty) && (k == 0 || cells.len() == 1) {
            self.cursor.path.pop();
            self.seq_mut().remove(i);
            self.cursor.pos = i;
            return true;
        }
        let (r, c) = (k / cols, k % cols);
        let row = cells[r * cols..(r + 1) * cols].iter().all(Vec::is_empty);
        let col = cells.iter().skip(c).step_by(cols).all(Vec::is_empty);
        if row && c == 0 && cells.len() > cols {
            self.remove_row();
        } else if col && cols > 1 {
            self.remove_column();
        } else if k == 0 {
            return self.leave(false);
        }
        if k > 0 {
            if let Some(p) = self.cursor.path.last_mut() {
                p.1 = p.1.min(k - 1);
            }
            // Tras quitar una columna, la celda anterior de la misma fila.
            if col && cols > 1 && !(row && c == 0) {
                if let Some(p) = self.cursor.path.last_mut() {
                    p.1 = r * (cols - 1) + c.saturating_sub(1);
                }
            }
            self.cursor.pos = self.seq().len();
        }
        true
    }

    // ------------------------------------------------------------ completado

    /// Letras que preceden al cursor y pueden ser el principio de una palabra.
    pub fn prefix(&self) -> Option<String> {
        if self.selection().is_some() || matches!(self.in_script(), Some(Node::Sub(_))) {
            return None;
        }
        let end = self.cursor.pos;
        let s = self.seq();
        if s.get(end).and_then(Node::char).is_some_and(is_letter) {
            return None;
        }
        let run: Vec<char> = s[run_start(s, end)..end]
            .iter()
            .filter_map(Node::char)
            .collect();
        // Las palabras completas de delante no cuentan.
        let parts = split_words(&run);
        let from = parts
            .iter()
            .rposition(|(a, b)| b - a > 1)
            .map_or(0, |k| parts[k].1);
        let last = parts.last().is_some_and(|(a, b)| b - a > 1);
        let from = if last { parts[parts.len() - 1].0 } else { from };
        let w: String = run[from..].iter().collect();
        (w.chars().count() >= 2).then_some(w)
    }

    /// Sustituye el prefijo por la palabra elegida y abre sus argumentos.
    pub fn complete(&mut self, prefix: &str, word: &str) {
        let n = prefix.chars().count();
        let end = self.cursor.pos;
        self.seq_mut().drain(end - n..end);
        self.cursor.pos = end - n;
        for c in word.chars() {
            self.symbol(c);
        }
        if is_function(word) && self.cursor.path.last().is_none_or(|p| p.0 != end - n) {
            self.open(Delim::Paren);
        }
    }
}

fn insert_column(cells: &mut Vec<Seq>, cols: usize, at: usize) {
    for r in (0..cells.len() / cols).rev() {
        cells.insert(r * cols + at, Vec::new());
    }
}
