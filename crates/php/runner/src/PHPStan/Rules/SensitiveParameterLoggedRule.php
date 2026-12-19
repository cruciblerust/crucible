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
use PhpParser\Node\Arg;
use PhpParser\Node\Expr\MethodCall;
use PhpParser\Node\Identifier;
use PHPStan\Analyser\Scope;
use PHPStan\Rules\IdentifierRuleError;
use PHPStan\Rules\Rule;
use PHPStan\Rules\RuleErrorBuilder;
use PHPStan\Type\ObjectType;
use PHPStan\Type\TypeCombinator;

use function array_keys;
use function sprintf;
use function strtolower;

/**
 * A parameter marked `#[\SensitiveParameter]` reaching the message or the
 * context of a PSR-3 logger: PHP keeps it out of stack traces, and a log
 * line puts it back in a file. The value is followed where it flows as it
 * is (SensitiveValue, SensitiveParameterVisitor); passed through any other
 * call, `hash()` or `strlen()`, it is not the value any more.
 *
 * @implements Rule<MethodCall>
 */
final class SensitiveParameterLoggedRule implements Rule
{
    private const string LOGGER = \Psr\Log\LoggerInterface::class;

    /** The method => the position of its message; the context follows it. */
    private const array METHODS = [
        'emergency' => 0, 'alert' => 0, 'critical' => 0, 'error' => 0,
        'warning'   => 0, 'notice' => 0, 'info' => 0, 'debug' => 0, 'log' => 1,
    ];

    public function getNodeType(): string
    {
        // A nullsafe call reaches rules as the method call it lowers to.
        return MethodCall::class;
    }

    /**
     * @return list<IdentifierRuleError>
     */
    public function processNode(Node $node, Scope $scope): array
    {
        if (!$node->name instanceof Identifier) {
            return [];
        }

        /** @var array<string, array<string, true>> $variables */
        $variables = $node->getAttribute(SensitiveParameterVisitor::ATTRIBUTE, []);
        $position  = self::METHODS[strtolower($node->name->toString())] ?? null;

        if ($variables === [] || $position === null) {
            return [];
        }

        // A nullable logger is still the logger the call reaches.
        $called = TypeCombinator::removeNull($scope->getType($node->var));

        if (!(new ObjectType(self::LOGGER))->isSuperTypeOf($called)->yes()) {
            return [];
        }

        $errors = [];

        foreach ($node->getArgs() as $index => $argument) {
            $where = $this->where($argument, $index, $position);

            if ($where === null) {
                continue;
            }

            foreach (array_keys(SensitiveValue::carried($argument, $variables)) as $name) {
                $errors[] = RuleErrorBuilder::message(sprintf(
                    'Parameter $%s is marked #[\SensitiveParameter] and reaches the %s of %s().',
                    $name,
                    $where,
                    $node->name->toString(),
                ))
                    ->identifier('sensitiveParameter.logged')
                    ->tip('Log a reference to it instead, or leave it out of the log.')
                    ->build();
            }
        }

        return $errors;
    }

    /** The argument's place in the PSR-3 signature: by its name when it has one, none when it is unpacked. */
    private function where(Arg $argument, int $index, int $position): ?string
    {
        if ($argument->unpack) {
            return null;
        }

        if ($argument->name instanceof Identifier) {
            return match ($argument->name->toString()) {
                'message' => 'message',
                'context' => 'context',
                default   => null,
            };
        }

        return match ($index) {
            $position     => 'message',
            $position + 1 => 'context',
            default       => null,
        };
    }
}
