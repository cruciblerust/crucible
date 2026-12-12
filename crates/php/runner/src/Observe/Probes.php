<?php

declare(strict_types=1);

namespace Crucible2\Runner\Observe;

use PhpToken;

/**
 * Puts the Observer's probes into a source, every line where it was: each
 * named function's body opens with `enter()`, each `return EXPR` passes its
 * value through `returned()`, and the body is wrapped so a call that throws
 * is told apart from one that returns. A generator is left as it is, and so
 * are a by-reference return's values. A closure, an arrow function and a
 * function inside a function are no function a docblock describes; they run
 * unwatched.
 *
 * Each bracket is matched with its own kind, `(` with `)` and `{` with `}`
 * (`{$` and `${` in a string open a brace), so a `#[` attribute, one token
 * that closes with a plain `]`, never shifts a count. A bracket is a token of
 * its own, told by its id: the text of a string's piece can be `)` alone, as
 * in `"CHECK ({$check})"`, and that is no bracket.
 */
final class Probes
{
    private const string OBSERVER = '\\' . Observer::class;

    /** @var list<PhpToken> */
    private array $tokens = [];

    /** @var array<int, string> token index => text put before it */
    private array $before = [];

    /** @var array<int, string> token index => text put after it */
    private array $after = [];

    public function rewrite(string $source): string
    {
        $this->tokens = PhpToken::tokenize($source);
        $this->before = [];
        $this->after  = [];
        $count        = count($this->tokens);

        $previous = null;
        for ($at = 0; $at < $count; $at++) {
            $token = $this->tokens[$at];
            // `use function name;` imports a function, it declares none.
            if ($token->is(T_FUNCTION) && $previous?->is(T_USE) !== true) {
                $at = $this->function($at) ?? $at;
            }
            if (!$token->isIgnorable()) {
                $previous = $token;
            }
        }

        $out = '';
        foreach ($this->tokens as $at => $token) {
            $out .= ($this->before[$at] ?? '') . $token->text . ($this->after[$at] ?? '');
        }

        return $out;
    }

    /** Probes the function whose keyword is at `$at`; the index to scan on from, or null to go on at the next token. */
    private function function(int $at): ?int
    {
        $name = $this->significant($at + 1);
        if ($name === null) {
            return null;
        }
        $byReference = self::char($this->tokens[$name], '&');
        if ($byReference) {
            $name = $this->significant($name + 1);
            if ($name === null) {
                return null;
            }
        }
        $named      = preg_match('/^[A-Za-z_]\w*$/', $this->tokens[$name]->text) === 1;
        $parameters = $this->find($name, '(');
        $close      = $parameters === null ? null : $this->closing($parameters, '(', ')');
        $body       = $close === null ? null : $this->bodyAfter($close);
        if ($body === null || self::char($this->tokens[$body], ';')) {
            return $body;
        }
        $end = $this->closing($body, '{', '}');
        if ($end === null) {
            return null;
        }
        if (!$named) {
            return $end;
        }
        for ($k = $body; $k < $end; $k++) {
            if ($this->tokens[$k]->is([T_YIELD, T_YIELD_FROM])) {
                return $end;
            }
        }

        $this->after[$body] = ' ' . self::OBSERVER . '::enter(__CLASS__, __FUNCTION__, \\func_get_args()); try {';
        $this->before[$end] = '} catch (\\Throwable $__crucibleThrown) { ' . self::OBSERVER . '::threw(); throw $__crucibleThrown; } finally { ' . self::OBSERVER . '::leave(); } ';
        if (!$byReference) {
            $this->returns($body + 1, $end);
        }

        return $end;
    }

    /** Each `return EXPR` between the two, its value passed through `returned()`; a nested function's are its own. */
    private function returns(int $from, int $to): void
    {
        for ($k = $from; $k < $to; $k++) {
            $token = $this->tokens[$k];
            if ($token->is(T_FUNCTION)) {
                $parameters = $this->find($k, '(');
                $close      = $parameters === null ? null : $this->closing($parameters, '(', ')');
                $body       = $close === null ? null : $this->bodyAfter($close);
                if ($body !== null) {
                    $k = self::char($this->tokens[$body], '{') ? ($this->closing($body, '{', '}') ?? $to) : $body;
                }

                continue;
            }
            if (!$token->is(T_RETURN)) {
                continue;
            }
            $start = $this->significant($k + 1);
            if ($start === null || self::char($this->tokens[$start], ';')) {
                continue;
            }
            $stop = $this->statementEnd($start, $to);
            if ($stop === null) {
                continue;
            }
            $this->before[$start] = self::OBSERVER . '::returned((';
            $this->before[$stop]  = '))';
            $k                    = $stop;
        }
    }

    /** The `;` that ends the statement starting at `$from`, outside every bracket of it. */
    private function statementEnd(int $from, int $to): ?int
    {
        $depth = 0;
        for ($k = $from; $k < $to; $k++) {
            $token = $this->tokens[$k];
            if (self::char($token, '(') || self::char($token, '[') || self::char($token, '{') || $token->is([T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES, T_ATTRIBUTE])) {
                $depth++;
            } elseif (self::char($token, ')') || self::char($token, ']') || self::char($token, '}')) {
                $depth--;
            } elseif (self::char($token, ';') && $depth === 0) {
                return $k;
            }
        }

        return null;
    }

    /** The `{` that opens the body after the parameter list closing at `$close`, or the `;` of a body-less one. */
    private function bodyAfter(int $close): ?int
    {
        for ($k = $close + 1, $count = count($this->tokens); $k < $count; $k++) {
            if (self::char($this->tokens[$k], '{') || self::char($this->tokens[$k], ';')) {
                return $k;
            }
        }

        return null;
    }

    /** The bracket that closes the one at `$open`, counting only its own kind. */
    private function closing(int $open, string $opener, string $closer): ?int
    {
        $depth = 0;
        for ($k = $open, $count = count($this->tokens); $k < $count; $k++) {
            $token = $this->tokens[$k];
            if (self::char($token, $opener) || ($opener === '{' && $token->is([T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES]))) {
                $depth++;
            } elseif (self::char($token, $closer) && --$depth === 0) {
                return $k;
            }
        }

        return null;
    }

    /** Whether the token is the one-character token `$char`, never a piece of a string that reads the same. */
    private static function char(PhpToken $token, string $char): bool
    {
        return $token->id === ord($char);
    }

    private function significant(int $from): ?int
    {
        for ($count = count($this->tokens); $from < $count; $from++) {
            if (!$this->tokens[$from]->isIgnorable()) {
                return $from;
            }
        }

        return null;
    }

    private function find(int $from, string $char): ?int
    {
        for ($count = count($this->tokens); $from < $count; $from++) {
            if (self::char($this->tokens[$from], $char)) {
                return $from;
            }
        }

        return null;
    }
}
