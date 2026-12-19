<?php

declare(strict_types=1);
/*
 * This file is part of Crucible.
 *
 * Copyright (c) 2026 Luciano Federico Pereira
 * Licensed under the MIT License.
 */

namespace Crucible2\Runner\PHPStan\Rules;

use PhpParser\Node;
use PhpParser\Node\Expr\ArrowFunction;
use PhpParser\Node\Expr\Assign;
use PhpParser\Node\Expr\AssignOp;
use PhpParser\Node\Expr\Closure;
use PhpParser\Node\Expr\Variable;
use PhpParser\Node\FunctionLike;
use PhpParser\Node\Name;
use PhpParser\Node\Stmt\Expression;
use PhpParser\NodeVisitorAbstract;

use function array_key_last;
use function array_pop;
use function is_string;
use function ltrim;
use function spl_object_id;
use function strtolower;

/**
 * Marks every node with the variables that hold a parameter marked
 * `#[\SensitiveParameter]` at that point of the function around it.
 *
 * A parameter holds itself. An assignment from an expression that carries
 * it (SensitiveValue) makes another variable hold it too, from that point
 * on. An assignment of something else replaces it only when it is a
 * statement of the function body itself, the one that always runs;
 * inside a branch or a loop it may not have run, and the value is still
 * followed. A closure holds its own sensitive parameters and what it
 * captures with `use`; an arrow function holds what the function around
 * it does. Read from the syntax tree, where a closure's parameter
 * attributes are; its reflection does not carry them.
 */
final class SensitiveParameterVisitor extends NodeVisitorAbstract
{
    public const string ATTRIBUTE = 'sensitiveParameters';

    /**
     * Per function, innermost last: what each variable holds, and the
     * assignments that are statements of the function body itself.
     *
     * @var list<array{variables: array<string, array<string, true>>, unconditional: array<int, true>}>
     */
    private array $frames = [];

    public function beforeTraverse(array $nodes): ?array
    {
        $this->frames = [];

        return null;
    }

    public function enterNode(Node $node): ?Node
    {
        $around = $this->frames === [] ? [] : $this->frames[array_key_last($this->frames)]['variables'];

        if ($node instanceof FunctionLike) {
            $this->frames[] = ['variables' => $this->held($node, $around), 'unconditional' => $this->unconditional($node)];

            return null;
        }

        if ($around !== []) {
            $node->setAttribute(self::ATTRIBUTE, $around);
        }

        return null;
    }

    public function leaveNode(Node $node): ?Node
    {
        if ($node instanceof FunctionLike) {
            array_pop($this->frames);

            return null;
        }

        if ($this->frames === [] || !($node instanceof Assign || $node instanceof AssignOp\Concat || $node instanceof AssignOp\Coalesce)) {
            return null;
        }

        if (!$node->var instanceof Variable || !is_string($node->var->name)) {
            return null;
        }

        $frame     = array_key_last($this->frames);
        $name      = $node->var->name;
        $variables = $this->frames[$frame]['variables'];
        $carried   = SensitiveValue::carried($node, $variables);
        $replaces  = $node instanceof Assign && isset($this->frames[$frame]['unconditional'][spl_object_id($node)]);

        if ($replaces) {
            unset($variables[$name]);
        }

        if ($carried !== []) {
            $variables[$name] = ($variables[$name] ?? []) + $carried;
        }

        $this->frames[$frame]['variables'] = $variables;

        return null;
    }

    /**
     * @param array<string, array<string, true>> $around
     *
     * @return array<string, array<string, true>>
     */
    private function held(FunctionLike $function, array $around): array
    {
        // A named function or method starts afresh; a closure keeps what
        // it captures, an arrow function all it can reach.
        $held = match (true) {
            $function instanceof ArrowFunction => $around,
            $function instanceof Closure       => $this->captured($function, $around),
            default                            => [],
        };

        foreach ($function->getParams() as $parameter) {
            if (!$parameter->var instanceof Variable || !is_string($parameter->var->name)) {
                continue;
            }

            $name = $parameter->var->name;
            unset($held[$name]);

            foreach ($parameter->attrGroups as $group) {
                foreach ($group->attrs as $attribute) {
                    if ($this->isSensitiveParameter($attribute->name)) {
                        $held[$name] = [$name => true];
                    }
                }
            }
        }

        return $held;
    }

    /**
     * @param array<string, array<string, true>> $around
     *
     * @return array<string, array<string, true>>
     */
    private function captured(Closure $closure, array $around): array
    {
        $captured = [];

        foreach ($closure->uses as $use) {
            if (is_string($use->var->name) && isset($around[$use->var->name])) {
                $captured[$use->var->name] = $around[$use->var->name];
            }
        }

        return $captured;
    }

    /**
     * The assignments written as statements of the function body itself.
     *
     * @return array<int, true>
     */
    private function unconditional(FunctionLike $function): array
    {
        $unconditional = [];

        foreach ($function->getStmts() ?? [] as $statement) {
            if ($statement instanceof Expression && $statement->expr instanceof Assign) {
                $unconditional[spl_object_id($statement->expr)] = true;
            }
        }

        return $unconditional;
    }

    private function isSensitiveParameter(Name $name): bool
    {
        $resolved = $name->getAttribute('resolvedName');

        return strtolower(ltrim($resolved instanceof Name ? $resolved->toString() : $name->toString(), '\\')) === 'sensitiveparameter';
    }
}
