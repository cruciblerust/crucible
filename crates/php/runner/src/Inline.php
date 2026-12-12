<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;
use LogicException;
use ParseError;
use PhpToken;
use ReflectionAttribute;
use ReflectionClass;
use ReflectionFunction;
use ReflectionFunctionAbstract;
use ReflectionMethod;
use Throwable;

/**
 * Tests written inside the project's own source, in Crucible's inline dialect (its DESIGN,
 * D-014 and D-035): `#[Check(args:, returns:, throws:, name:)]` on a function or method, and
 * `@crucible <expression>` lines in a docblock.
 *
 * A source file becomes a registry like a test file's: one test per documented member and
 * kind, whose dataset rows are its checks, keyed by their name or `check N`, or its doctests,
 * keyed `crucible N`. So an id reads as Crucible writes it, `app/Size.php::Size::format#a KiB`,
 * and the filter, coverage and report take it as they take any other.
 *
 * The attribute is read for its arguments and never built, so its class need not exist: the
 * tests are Crucible's dialect, read as written.
 */
final class Inline
{
    /** The attribute a check is, by the name the source imports. */
    public const string CHECK = 'LucianoPereira\\Crucible\\Attributes\\Check';

    /** A doctest: `@crucible` and an expression on a docblock line. `@crucible-…` is none. */
    public const string DOCTEST = '/^[ \t]*\**[ \t]*@crucible[ \t]+(.+)$/m';

    /** The check's parameters in their order, for one written without names. */
    private const array PARAMETERS = ['args', 'returns', 'throws', 'name'];

    /**
     * The tests the file at `$path` declares. A check or doctest that cannot run as written,
     * two checks of one name or an expression that does not parse, is the file's load error.
     */
    public static function registry(string $path): Registry
    {
        $source = @file_get_contents($path);
        if ($source === false) {
            throw new LogicException("cannot read {$path}");
        }

        // What this require adds to the function table came from the file. A file the
        // bootstrap loaded already adds nothing, so every function is asked where it lives.
        $resolved = realpath($path) ?: $path;
        $before   = in_array($resolved, get_included_files(), true) ? [] : get_defined_functions()['user'];
        require_once $path;
        $functions = array_diff(get_defined_functions()['user'], $before);

        $registry = new Registry();
        foreach (self::classes($source) as $class) {
            if (!class_exists($class, false)) {
                continue;
            }
            $reflection = new ReflectionClass($class);
            $namespace  = $reflection->getNamespaceName();
            self::doctests($registry, $reflection->getDocComment(), $reflection->getShortName(), $namespace);
            foreach ($reflection->getMethods() as $method) {
                if ($method->getDeclaringClass()->getName() !== $class) {
                    continue;
                }
                $name = $reflection->getShortName() . '::' . $method->getName();
                self::checks($registry, $method, $reflection, $name);
                self::doctests($registry, $method->getDocComment(), $name, $namespace);
            }
        }
        foreach ($functions as $function) {
            $reflection = new ReflectionFunction($function);
            if ($reflection->getFileName() !== $resolved) {
                continue;
            }
            self::checks($registry, $reflection, null, $reflection->getShortName());
            self::doctests($registry, $reflection->getDocComment(), $reflection->getShortName(), $reflection->getNamespaceName());
        }

        return $registry;
    }

    /**
     * One test whose rows are the member's checks, in the order written. `returns` is
     * compared as toEqual compares; `throws` expects that exception instead; a check with
     * neither claims the call completes.
     *
     * @param ?ReflectionClass<object> $class
     */
    private static function checks(Registry $registry, ReflectionFunctionAbstract $target, ?ReflectionClass $class, string $name): void
    {
        $attributes = array_values(array_filter(
            $target->getAttributes(),
            static fn (ReflectionAttribute $attribute): bool => $attribute->getName() === self::CHECK,
        ));
        if ($attributes === []) {
            return;
        }

        $rows = [];
        foreach ($attributes as $index => $attribute) {
            $given   = self::named($attribute->getArguments());
            $expects = array_key_exists('returns', $given);
            $throws  = $given['throws'] ?? null;
            if ($expects && $throws !== null) {
                throw new LogicException("#[Check] on {$name} claims both returns: and throws:; a check makes one claim");
            }
            $case = (string) ($given['name'] ?? 'check ' . ($index + 1));
            if (array_key_exists($case, $rows)) {
                throw new LogicException("#[Check] on {$name}: two checks are named `{$case}`");
            }
            $rows[$case] = [(array) ($given['args'] ?? []), $expects, $given['returns'] ?? null, $throws];
        }

        $invoker = self::invoker($target, $class, $name);
        $body    = static function (array $args, bool $expects, mixed $returns, ?string $throws) use ($invoker, $name): mixed {
            try {
                $result = $invoker()(...$args);
            } catch (Throwable $thrown) {
                if ($throws === null) {
                    throw $thrown;
                }
                if (!$thrown instanceof $throws) {
                    throw new AssertionFailed("Expected {$name} to throw {$throws}, it threw " . $thrown::class . ': ' . $thrown->getMessage());
                }
                Assertions::$count++;

                return null;
            }
            if ($throws !== null) {
                throw new AssertionFailed("Expected {$name} to throw {$throws}, and it returned " . Export::value($result));
            }
            if ($expects) {
                (new Expectation($result))->toEqual($returns);
            } else {
                // Completing is the claim.
                Assertions::$count++;
            }

            return $result;
        };

        $registry->tests[] = (new TestCall($name, $body, []))->with($rows);
    }

    /**
     * How a check reaches its target, a fresh instance for each check of a method that needs
     * one. A closure from reflection is bound into the declaring class, so a private helper
     * is checked where it lives.
     *
     * @param ?ReflectionClass<object> $class
     *
     * @return Closure(): Closure
     */
    private static function invoker(ReflectionFunctionAbstract $target, ?ReflectionClass $class, string $name): Closure
    {
        if ($target instanceof ReflectionFunction) {
            return static fn (): Closure => $target->getClosure();
        }
        if (!$target instanceof ReflectionMethod || $class === null) {
            throw new LogicException("#[Check] on {$name}: no function or method to call");
        }
        if ($target->isStatic()) {
            return static fn (): Closure => $target->getClosure(null);
        }
        if ($target->isAbstract() || $class->isAbstract()) {
            throw new LogicException("#[Check] on {$name}: an abstract method has nothing to call; check a concrete class");
        }
        $constructor = $class->getConstructor();
        if ($constructor !== null && $constructor->getNumberOfRequiredParameters() > 0) {
            throw new LogicException("#[Check] on {$name}: the constructor needs arguments, so no instance can be made; check a static method, or write a doctest");
        }

        return static fn (): Closure => $target->getClosure($class->newInstance());
    }

    /** One test whose rows are the member's doctests, each compiled now in its namespace. */
    private static function doctests(Registry $registry, string|false $docComment, string $name, string $namespace): void
    {
        if ($docComment === false || !str_contains($docComment, '@crucible')) {
            return;
        }
        preg_match_all(self::DOCTEST, $docComment, $matches);

        $rows = [];
        foreach ($matches[1] as $expression) {
            // A docblock on one line leaves its closer on the tag's.
            $expression = rtrim((string) preg_replace('~\s*\*/\s*$~', '', $expression));
            if ($expression !== '') {
                $rows['crucible ' . (count($rows) + 1)] = [self::compile($expression, $namespace, $name)];
            }
        }
        if ($rows === []) {
            return;
        }

        $registry->tests[] = (new TestCall($name, static fn (Closure $expression): mixed => $expression(), []))->with($rows);
    }

    /**
     * The expression as a closure in the member's namespace, so its sibling classes read by
     * their short names; the file's `use` imports do not reach it. In parentheses, so it is one
     * expression or does not parse.
     */
    private static function compile(string $expression, string $namespace, string $where): Closure
    {
        $prefix = $namespace === '' ? '' : "namespace {$namespace}; ";
        try {
            $closure = eval($prefix . 'return static function (): mixed { return (' . $expression . '); };');
        } catch (ParseError $e) {
            throw new LogicException("the @crucible doctest on {$where} does not parse: {$e->getMessage()}, in `{$expression}`");
        }
        if (!$closure instanceof Closure) {
            throw new LogicException("the @crucible doctest on {$where} is not one expression: `{$expression}`");
        }

        return $closure;
    }

    /**
     * The check's arguments by name, a positional one named by its place.
     *
     * @param array<array-key, mixed> $arguments
     *
     * @return array<string, mixed>
     */
    private static function named(array $arguments): array
    {
        $named = [];
        foreach ($arguments as $key => $value) {
            $named[is_int($key) ? (self::PARAMETERS[$key] ?? (string) $key) : $key] = $value;
        }

        return $named;
    }

    /**
     * The classes the source declares, by their full names: a class keyword before a name,
     * never `::class` or `new class`.
     *
     * @return list<string>
     */
    private static function classes(string $source): array
    {
        $tokens = array_values(array_filter(
            PhpToken::tokenize($source),
            static fn (PhpToken $token): bool => !$token->is([T_WHITESPACE, T_COMMENT, T_DOC_COMMENT]),
        ));
        $namespace = '';
        $classes   = [];
        foreach ($tokens as $at => $token) {
            $previous = $tokens[$at - 1] ?? null;
            $next     = $tokens[$at + 1] ?? null;
            if ($token->is(T_NAMESPACE) && $next !== null && $next->is([T_STRING, T_NAME_QUALIFIED])) {
                $namespace = $next->text;
            } elseif ($token->is(T_CLASS) && $next !== null && $next->is(T_STRING)
                && ($previous === null || !$previous->is([T_DOUBLE_COLON, T_NEW]))) {
                $classes[] = ltrim($namespace . '\\' . $next->text, '\\');
            }
        }

        return $classes;
    }
}
