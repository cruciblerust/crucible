<?php

declare(strict_types=1);

namespace Fixture\Modules\Chat\Handlers;

use Fixture\Modules\Chat\{Room, Topic as Subject};

final class Ping
{
    public function __invoke(Room $room): Subject
    {
        return Subject::Room;
    }
}
