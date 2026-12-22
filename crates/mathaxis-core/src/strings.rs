//! Todas las cadenas visibles de MathAxis, en español e inglés.
//!
//! `{0}`, `{1}`… se sustituyen por los argumentos del mensaje.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Es,
    En,
}

macro_rules! strings {
    ($($k:ident = $es:literal | $en:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum S { $($k,)* }
        impl S {
            pub const ALL: &'static [S] = &[$(S::$k,)*];
            pub fn text(self, l: Lang) -> &'static str {
                match (self, l) {
                    $((S::$k, Lang::Es) => $es, (S::$k, Lang::En) => $en,)*
                }
            }
        }
    };
}

/// Mensaje traducible con sus datos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub id: S,
    pub args: Vec<String>,
}

impl Msg {
    pub fn with(id: S, args: impl IntoIterator<Item = String>) -> Msg {
        Msg {
            id,
            args: args.into_iter().collect(),
        }
    }

    pub fn text(&self, l: Lang) -> String {
        fill(self.id.text(l), &self.args)
    }
}

impl From<S> for Msg {
    fn from(id: S) -> Msg {
        Msg {
            id,
            args: Vec::new(),
        }
    }
}

impl std::fmt::Display for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text(Lang::En))
    }
}

impl std::error::Error for Msg {}

/// Sustituye `{0}`, `{1}`… por los argumentos.
pub fn fill(template: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find('}').unwrap_or(0);
        match rest
            .get(1..end.max(1))
            .and_then(|n| n.parse::<usize>().ok())
        {
            Some(k) => {
                out.push_str(args.get(k).map_or("", String::as_str));
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

strings! {
    // --- Análisis de una fila ---
    BadNumber = "«{0}» no es un número válido" | "“{0}” is not a valid number",
    BadChar = "El carácter «{0}» no se reconoce" | "Unknown character “{0}”",
    OpenSubscript = "Falta cerrar la llave del subíndice" | "The subscript brace is not closed",
    BadSubscript = "El subíndice debe tener letras o números" | "A subscript needs letters or digits",
    TooLong = "La fila es demasiado larga" | "The row is too long",
    TooDeep = "Hay demasiados paréntesis anidados" | "Too many nested parentheses",
    TooComplex = "La expresión es demasiado compleja" | "The expression is too complex",
    ReservedName = "«{0}» es una coordenada; elige otro nombre" | "“{0}” is a coordinate; choose another name",
    ExpectedVariable = "Aquí se espera una variable" | "A variable is expected here",
    Expected = "Falta «{0}»" | "“{0}” is missing",
    MixedRelation = "No se pueden mezclar igualdades e inecuaciones en una fila" | "Equalities and inequalities cannot be mixed in one row",
    RangeMisplaced = "Un intervalo se escribe al final: «, t = 0..5»" | "A range goes at the end: “, t = 0..5”",
    ExpectedRange = "Tras la coma se espera un intervalo: «t = 0..5»" | "A range is expected after the comma: “t = 0..5”",
    RepeatedRange = "«{0}» está repetida" | "“{0}” is repeated",
    TooManyRanges = "Como máximo dos intervalos" | "Two ranges at most",
    EmptyExpr = "Falta la expresión" | "The expression is missing",
    ExpectedExpr = "Se espera una expresión, no una ecuación" | "An expression is expected, not an equation",
    UnexpectedEnd = "La expresión está incompleta" | "The expression is incomplete",
    ExtraParen = "Sobra un paréntesis de cierre" | "Unmatched closing parenthesis",
    ExtraBracket = "Sobra un corchete o una llave de cierre" | "Unmatched closing bracket or brace",
    EmptyAbs = "El valor absoluto está vacío" | "The absolute value is empty",
    OpenAbs = "Falta cerrar el valor absoluto con «|»" | "The absolute value is not closed with “|”",
    MissingOperand = "Falta un operando aquí" | "An operand is missing here",
    ExpectedCondition = "Se espera una condición como «x > 0»" | "A condition such as “x > 0” is expected",
    NeedsParens = "Escribe los argumentos entre paréntesis: {0}(…)" | "Write the arguments in parentheses: {0}(…)",
    EmptyParens = "Los paréntesis están vacíos" | "The parentheses are empty",
    Arity = "Argumentos de {0}: hacen falta {1} y hay {2}" | "Arguments of {0}: {1} needed, {2} given",
    InverseNotation = "Para la inversa usa a{0}(x); para el recíproco, 1/{0}(x)" | "Use a{0}(x) for the inverse or 1/{0}(x) for the reciprocal",
    MissingArgument = "Falta el argumento de {0}" | "{0} has no argument",
    RaggedMatrix = "Todas las filas de la matriz deben tener el mismo tamaño" | "Every row of the matrix must have the same length",
    MatrixTooBig = "La matriz supera el tamaño máximo de 32×32" | "The matrix is larger than 32×32",

    // --- Significado de una fila ---
    UnknownFunction = "La función «{0}» no está definida" | "The function “{0}” is not defined",
    UndefinedSymbol = "«{0}» no está definido" | "“{0}” is not defined",
    OpNotNumeric = "El resultado de {0} no puede usarse dentro de otra expresión" | "The result of {0} cannot be used inside another expression",
    OpAlone = "{0} debe ir sola en su fila" | "{0} must be alone in its row",
    VectorNotNumber = "Aquí se espera un número, no un vector" | "A number is expected here, not a vector",
    MatrixNotNumber = "Aquí se espera un número, no una matriz" | "A number is expected here, not a matrix",
    Cycle = "Definición circular: {0}" | "Circular definition: {0}",
    Repeated = "«{0}» ya está definido en otra fila" | "“{0}” is already defined in another row",
    FunctionNeedsArgs = "«{0}» es una función: escribe {0}(x)" | "“{0}” is a function: write {0}(x)",
    ScalarArgs = "Los argumentos de {0} deben ser números" | "The arguments of {0} must be numbers",
    PrimeOneVar = "La notación {0}' requiere una función de una variable; usa diff o grad" | "{0}' needs a function of one variable; use diff or grad",
    NeedsOneVar = "«{0}» tiene {1} variables y aquí se necesita una" | "“{0}” has {1} variables and one is needed here",
    NeedsTwoVars = "«{0}» tiene {1} variables y aquí se necesitan dos" | "“{0}” has {1} variables and two are needed here",
    NotAVariable = "«{0}» no es una variable" | "“{0}” is not a variable",
    WhichVariable = "Indica respecto a qué variable: diff(f, x)" | "Say which variable: diff(f, x)",
    BadOrder = "El orden de derivación debe ser un entero entre 0 y 12" | "The derivative order must be an integer from 0 to 12",
    BadTaylorOrder = "El grado debe ser un entero entre 0 y {0}" | "The degree must be an integer from 0 to {0}",
    NotDifferentiable = "No se puede derivar {0} respecto a ese argumento" | "{0} cannot be differentiated with respect to that argument",
    NotAnalytic = "La función no admite serie de Taylor en ese punto" | "The function has no Taylor series at that point",
    EssentialSingularity = "La función no está acotada en ese punto y no admite serie de Taylor" | "The function is unbounded at that point and has no Taylor series",
    OutsideDomain = "El punto está fuera del dominio de la función" | "The point is outside the domain of the function",
    PoleAt = "La función tiene un polo en {0}" | "The function has a pole at {0}",
    SeriesPrecision = "No se han podido obtener suficientes términos de la serie" | "Not enough terms of the series could be obtained",
    NoSeries = "No hay serie de Taylor para {0}" | "There is no Taylor series for {0}",
    SizeMismatch = "Los tamaños no son compatibles: {0} y {1}" | "Incompatible sizes: {0} and {1}",
    NeedsSquare = "La matriz debe ser cuadrada y es {0}" | "The matrix must be square and it is {0}",
    NeedsMatrix = "Aquí se espera una matriz: [[1,2],[3,4]]" | "A matrix is expected here: [[1,2],[3,4]]",
    SingularMatrix = "La matriz es singular: no tiene inversa" | "The matrix is singular: it has no inverse",
    PowerTooBig = "El exponente de una matriz no puede superar 64" | "A matrix exponent cannot exceed 64",
    MatrixPower = "El exponente de una matriz debe ser un entero" | "A matrix exponent must be an integer",
    UseInv = "Para una matriz tan grande usa inv(A)" | "Use inv(A) for a matrix this large",
    MatrixPlusNumber = "No se puede sumar un número a una matriz" | "A number cannot be added to a matrix",
    VectorPlusNumber = "No se puede sumar un número a un vector" | "A number cannot be added to a vector",
    VectorProduct = "El producto de dos vectores no está definido" | "The product of two vectors is not defined",
    TransformSize = "transform admite matrices 2×2 y 3×3, no {0}" | "transform takes 2×2 and 3×3 matrices, not {0}",
    NeedsVector = "Aquí se espera un vector como (1, 2, 3)" | "A vector such as (1, 2, 3) is expected here",
    NeedsVector3 = "Aquí se espera un vector de tres componentes" | "A vector with three components is expected here",
    TupleSize = "Un punto o una curva tiene 2 o 3 componentes" | "A point or a curve has 2 or 3 components",
    SurfaceNeeds3 = "Una superficie paramétrica tiene 3 componentes" | "A parametric surface has 3 components",
    FieldSize = "Un campo vectorial tiene tantas componentes como variables: F(x,y) = (…, …)" | "A vector field has as many components as variables: F(x,y) = (…, …)",
    RangeVariable = "«{0}» no es un argumento de la función" | "“{0}” is not an argument of the function",
    Inequality3D = "Las inecuaciones solo se dibujan en el plano" | "Inequalities are only drawn on the plane",
    NoCoordinates = "La ecuación no contiene coordenadas que dibujar" | "The equation has no coordinates to draw",
    UseEquation = "Con z escribe una ecuación, como x + y + z = 1" | "With z, write an equation such as x + y + z = 1",
    DefineAsFunction = "Depende de coordenadas; escríbela como función: {0}" | "It depends on coordinates; write it as a function: {0}",
    UnexpectedCoord = "«{0}» no tiene sentido aquí: es una coordenada sin definir" | "“{0}” has no meaning here: it is an undefined coordinate",
    RevolveAxis = "El eje de revolución debe ser x o y" | "The axis of revolution must be x or y",
    ContourLevels = "Indica una lista de niveles, [0, 1, 2], o su número, entre 1 y 60" | "Give a list of levels, [0, 1, 2], or how many, from 1 to 60",
    NoEquationFor = "No hay ninguna ecuación diferencial para «{0}»" | "There is no differential equation for “{0}”",
    OrderTooHigh = "El orden máximo de una ecuación es {0}" | "The highest order of an equation is {0}",
    TooManyStates = "El sistema tiene más de {0} estados" | "The system has more than {0} states",
    InitOrder = "«{0}» no es un estado: la condición es de orden demasiado alto" | "“{0}” is not a state: the condition has too high an order",
    InitTimes = "Todas las condiciones iniciales deben darse en el mismo instante" | "Every initial condition must be given at the same time",

    // --- Documento ---
    NoSuchRow = "No existe la expresión «{0}»" | "There is no expression “{0}”",
    NoSuchParam = "No existe el parámetro «{0}»" | "There is no parameter “{0}”",
    TooManyRows = "Un proyecto admite {0} filas como máximo" | "A project holds {0} rows at most",
    TooManyParams = "Un proyecto admite {0} parámetros como máximo" | "A project holds {0} parameters at most",
    DuplicateId = "Identificador de fila vacío o repetido: «{0}»" | "Empty or repeated row identifier: “{0}”",
    BadColor = "«{0}» no es un color; usa #RRGGBB" | "“{0}” is not a color; use #RRGGBB",
    BadParamName = "«{0}» no puede ser un parámetro" | "“{0}” cannot be a parameter",
    BadParamRange = "Los límites, el paso o la velocidad de «{0}» no son válidos" | "The limits, step or speed of “{0}” are not valid",
    BadView = "La vista contiene valores no válidos" | "The view has invalid values",
    BadBounds = "Cada límite inferior debe ser menor que el superior" | "Each lower bound must be less than the upper one",
    TooManyClips = "Como máximo {0} planos de corte" | "{0} clip planes at most",
    BadClip = "La normal de un plano de corte no puede ser nula" | "The normal of a clip plane cannot be zero",
    BadStudy = "El barrido no es válido: revisa el intervalo y el número de valores" | "The sweep is not valid: check the range and the number of values",
    BadSimulation = "La configuración de la simulación no es válida" | "The simulation settings are not valid",
    TooManyStarts = "Como máximo {0} condiciones iniciales a la vez" | "{0} simultaneous initial conditions at most",
    BadProject = "El proyecto está dañado: {0}" | "The project is damaged: {0}",
    NotAProject = "El archivo no es un proyecto de MathAxis" | "The file is not a MathAxis project",
    NewerProject = "El proyecto usa el formato {0} y esta versión admite hasta el {1}. Actualiza MathAxis." | "The project uses format {0} and this version supports up to {1}. Update MathAxis.",
    ProjectTooBig = "El proyecto supera los 16 MB" | "The project is larger than 16 MB",
    CannotRead = "No se puede leer {0}: {1}" | "Cannot read {0}: {1}",
    CannotWrite = "No se puede escribir {0}: {1}" | "Cannot write {0}: {1}",

    // --- Resultados ---
    NotDefined = "No está definido" | "Undefined",
    Overflow = "Desborda la precisión numérica" | "Overflows the numeric range",
    Cancelled = "Cálculo cancelado" | "Calculation cancelled",
    IntegralLoose = "No alcanza la precisión buscada; fíjate en el error estimado" | "The target accuracy was not reached; mind the estimated error",
    IntegralUndefined = "La función no está definida en todo el intervalo" | "The function is not defined on the whole interval",
    IntegralDivergent = "La integral diverge" | "The integral diverges",
    NoTangent = "La función no tiene derivada en ese punto" | "The function has no derivative at that point",
    Slope = "Pendiente" | "Slope",
    Normal = "Vector normal" | "Normal vector",
    AlwaysZero = "La función es cero en todo el intervalo" | "The function is zero on the whole interval",
    AlwaysConstant = "La función es constante en el intervalo" | "The function is constant on the interval",
    SameFunction = "Las dos funciones coinciden en el intervalo" | "Both functions are equal on the interval",
    NoRoots = "No hay raíces en el intervalo" | "No roots in the interval",
    NoExtrema = "No hay extremos locales en el intervalo" | "No local extrema in the interval",
    NoCrossings = "No hay intersecciones en el intervalo" | "No intersections in the interval",
    NoneFoundPartial = "No se ha encontrado ninguno, pero la búsqueda no es completa" | "None found, but the search was not exhaustive",
    MaybeMore = "Puede haber más: la búsqueda alcanzó su límite" | "There may be more: the search reached its limit",
    DoubleRoot = "Raíz múltiple" | "Multiple root",
    Maximum = "Máximo" | "Maximum",
    Minimum = "Mínimo" | "Minimum",
    FiniteInterval = "El intervalo debe ser finito y no vacío" | "The interval must be finite and non-empty",
    RevolveSides = "Para girar sobre el eje y, el intervalo no puede cruzar x = 0" | "To revolve about the y axis, the interval cannot cross x = 0",
    Volume = "Volumen" | "Volume",
    LateralArea = "Área lateral" | "Lateral area",
    LevelsAuto = "{0} niveles repartidos en la vista" | "{0} levels spread over the view",
    LevelsList = "Niveles: {0}" | "Levels: {0}",
    Condition = "Número de condición" | "Condition number",
    Singular = "infinito, la matriz es singular" | "infinite, the matrix is singular",
    IllConditioned = "Matriz mal condicionada: se pierden unas {0} cifras" | "Ill-conditioned matrix: about {0} digits are lost",
    NoConvergence = "El algoritmo no converge para esta matriz" | "The algorithm does not converge for this matrix",
    NumericRank = "Rango numérico" | "Numerical rank",
    LuForm = "P A = L U" | "P A = L U",
    QrForm = "A = Q R" | "A = Q R",
    SvdForm = "A = U Σ Vᵀ" | "A = U Σ Vᵀ",
    NotDiagonalizable = "La matriz no es diagonalizable" | "The matrix is not diagonalizable",
    MaybeNotDiagonalizable = "La matriz no es diagonalizable con la precisión numérica disponible" | "The matrix is not diagonalizable to the available numerical precision",
    UniqueSolution = "Solución única" | "Unique solution",
    InfiniteSolutions = "Infinitas soluciones" | "Infinitely many solutions",
    NoSolution = "Sistema incompatible: no tiene solución" | "Inconsistent system: no solution",
    Particular = "Solución particular" | "Particular solution",
    FreeDirection = "Dirección libre" | "Free direction",
    LeastSquares = "Mínimos cuadrados" | "Least squares",
    Residual = "Norma del residuo" | "Residual norm",
    AreaFactor = "Factor de área (determinante)" | "Area factor (determinant)",
    VolumeFactor = "Factor de volumen (determinante)" | "Volume factor (determinant)",
    EigenDirection = "Dirección propia, λ ≈ {0}" | "Eigendirection, λ ≈ {0}",
    NoRealDirections = "Sin direcciones propias reales" | "No real eigendirections",

    // --- Ejemplos ---
    ExTangent = "Superficie y plano tangente" | "Surface and tangent plane",
    ExSaddle = "Silla de montar con curvas de nivel" | "Saddle with contour lines",
    ExTorus = "Toro paramétrico" | "Parametric torus",
    ExHelix = "Hélice" | "Helix",
    ExGyroid = "Esfera y giroide implícitos" | "Implicit sphere and gyroid",
    ExCardioid = "Cardioide polar" | "Polar cardioid",
    ExRevolution = "Sólido de revolución" | "Solid of revolution",
    ExField = "Flujo en un campo vectorial" | "Flow in a vector field",
    ExTransform = "Transformación lineal y autovectores" | "Linear map and eigenvectors",
    ExLorenz = "Atractor de Lorenz" | "Lorenz attractor",
    ExPendulum = "Péndulo doble" | "Double pendulum",
    ExPredator = "Depredador-presa con retrato de fases" | "Predator-prey with phase portrait",
    ExLogistic = "Bifurcación logística" | "Logistic bifurcation",
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_match_in_both_languages() {
        let holes = |s: &str| {
            (0..9)
                .filter(|k| s.contains(&format!("{{{k}}}")))
                .collect::<Vec<_>>()
        };
        for s in S::ALL {
            let (es, en) = (s.text(Lang::Es), s.text(Lang::En));
            assert!(!es.is_empty() && !en.is_empty());
            assert_eq!(holes(es), holes(en), "{s:?}");
        }
        assert_eq!(
            fill("a {1} {x} {0}", &["p".into(), "q".into()]),
            "a q {x} p"
        );
    }
}
