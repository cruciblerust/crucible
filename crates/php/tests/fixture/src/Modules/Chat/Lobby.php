<?php

declare(strict_types=1);

namespace Fixture\Modules\Chat;

// A method call, a named argument and a label named like the module's Topic are no use of it.
final class Lobby
{
    public function open(Room $room): void
    {
        $room->Topic(Topic: 1);
        $room?->Topic(1);
        goto Topic;
        Topic:
    }
}
