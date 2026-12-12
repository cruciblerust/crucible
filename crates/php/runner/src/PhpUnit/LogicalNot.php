<?php

declare(strict_types=1);

namespace Crucible2\Runner\PhpUnit;

/**
 * Answers `PHPUnit\Framework\Constraint\LogicalNot`: holds where the
 * constraint it wraps does not. Laravel's assertDatabaseMissing() wraps its
 * HasInDatabase in one.
 */
final class LogicalNot extends Constraint
{
    public function __construct(private readonly Constraint $constraint) {}

    public function toString(): string
    {
        return 'not ' . $this->constraint->toString();
    }

    public function count(): int
    {
        return count($this->constraint);
    }

    protected function matches(mixed $other): bool
    {
        return !$this->constraint->evaluate($other, '', true);
    }

    protected function failureDescription(mixed $other): string
    {
        return 'it is not so that ' . $this->constraint->failureDescription($other);
    }
}
